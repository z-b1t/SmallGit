mod preload;
mod workspaces;

use super::*;
use std::{sync::mpsc, thread};
pub(super) use workspaces::Workspaces;

const TAB_COLORS: [(&str, u32); 8] = [
    ("红色", 0xc43b46),
    ("橙色", 0xbc520f),
    ("黄色", 0x956900),
    ("绿色", 0x21804b),
    ("青色", 0x007c83),
    ("蓝色", 0x2866cc),
    ("紫色", 0x7646bf),
    ("粉色", 0xb53682),
];

pub(super) fn parked_bytes(tab: &State) -> usize {
    preload::estimate_bytes(&tab.repo, &tab.patch)
        + tab
            .search
            .page
            .log
            .iter()
            .map(|c| 512 + c.subject.len() + c.author.len() + c.parents.len() * 80)
            .sum::<usize>()
        + tab.details.info.message.len()
        + tab.files.iter().map(preload::file_bytes).sum::<usize>()
        + (tab.files.capacity() - tab.files.len()) * size_of::<File>()
}

pub struct TabLoad {
    pub root: PathBuf,
    scope: Scope,
    preview: Option<(Source, File)>,
    preload_budget: Option<usize>,
}

pub struct TabResult {
    root: PathBuf,
    data: git::Result<TabData>,
}

enum TabData {
    Prepared(Box<State>),
    Refresh {
        repo: Box<Repo>,
        preview: Option<Box<(Source, File, Patch)>>,
    },
}

impl TabLoad {
    pub fn read(self, git: &Git) -> TabResult {
        let data = git
            .load_bounded(|_| self.scope, self.preload_budget.unwrap_or(usize::MAX))
            .and_then(|repo| {
                if !library::same_path(&self.root, &repo.root) {
                    return Err("仓库目录已发生变化，请重新打开。".into());
                }
                if let Some(budget) = self.preload_budget {
                    if preload::estimate_bytes(&repo, &Patch::default()) > budget {
                        return Err(git::PRELOAD_FULL.into());
                    }
                    // Build file indices and the initial patch off the UI thread.
                    let mut tab = State::prepare_restored(repo, git);
                    tab.preload_bytes = preload::estimate_bytes(&tab.repo, &tab.patch);
                    return Ok(TabData::Prepared(tab));
                }
                // Keep the cached diff visible until its replacement is ready. A
                // changed file or source will go through the normal selection path.
                let preview = self.preview.and_then(|(source, file)| {
                    let files = match source {
                        Source::Work => &repo.status.work,
                        Source::Index => &repo.status.staged,
                        Source::History { .. } => return None,
                    };
                    if file.code == 'U' || !files.contains(&file) {
                        return None;
                    }
                    let patch = git.patch(&source, &file).ok()?;
                    Some(Box::new((source, file, patch)))
                });
                Ok(TabData::Refresh {
                    repo: Box::new(repo),
                    preview,
                })
            });
        TabResult {
            root: self.root,
            data,
        }
    }
}

// The active state stays in Desktop so the workspace can borrow it independently
// of the tab strip. Inactive states retain their draft, filters and selection.
pub struct Tabs {
    pub library: library::Library,
    pub(super) workspaces: Workspaces,
    pub(super) other: Vec<State>,
    active: usize,
    grab_x: f32,
    dragged: Option<PathBuf>,
    pub(super) next: Option<usize>,
    close: Option<usize>,
    closing_active: bool,
    validation: Option<mpsc::Receiver<PathBuf>>,
    preload: preload::Queue,
}

impl Tabs {
    pub fn startup(
        library: library::Library,
        current: &mut State,
        path: &mut Option<PathBuf>,
    ) -> Self {
        if let Some(file) = library.workspaces_file() {
            current.request(Job::Restore(file, path.take()));
        }
        Self {
            workspaces: Workspaces::default(),
            library,
            other: Vec::new(),
            active: 0,
            grab_x: 0.,
            dragged: None,
            next: None,
            close: None,
            closing_active: false,
            validation: None,
            preload: preload::Queue::default(),
        }
    }

    pub fn restore(
        &mut self,
        current: &mut State,
        opened: Option<git::Result<Box<Repo>>>,
        ui: &mut Ui<'_>,
    ) {
        let session = self.workspaces.current_mut();
        if session.skipped > 0 {
            ui.toast(format_args!(
                "已跳过 {} 个不可用的仓库",
                std::mem::take(&mut session.skipped)
            ));
        }
        let repo = match opened {
            Some(Ok(repo)) => {
                session.active = session
                    .roots
                    .iter()
                    .position(|p| library::same_path(p, &repo.root))
                    .unwrap_or_else(|| {
                        session.roots.push(repo.root.clone());
                        session.roots.len() - 1
                    });
                Some(*repo)
            }
            Some(Err(e)) => {
                current.error = e;
                ui.open_dialog("error");
                None
            }
            None => None,
        };
        if session.roots.is_empty() {
            return;
        }
        self.active = session.active;
        // The active repository always gets the first load exclusively.
        let mut drafts = std::mem::take(&mut session.drafts);
        self.other = session
            .roots
            .iter()
            .map(|root| {
                let mut tab = State::restored_tab(root.clone(), current.settings.clone());
                if let Some(draft) = drafts.remove(root) {
                    tab.draft = draft;
                }
                tab
            })
            .collect();
        let mut selected = self.other.remove(self.active);
        selected.error = std::mem::take(&mut current.error);
        *current = selected;
        self.workspaces.changed = true;
        if let Some(repo) = repo {
            self.library.remember(&repo);
            current.reopen(repo);
        }
        // Never wait for a disconnected drive before displaying the selected repo.
        if !self.other.is_empty() {
            if current.settings.preload {
                self.preload.schedule();
            }
            let roots: Vec<_> = self.other.iter().map(|s| s.repo.root.clone()).collect();
            let (send, receive) = mpsc::channel();
            self.validation = Some(receive);
            let wake = ui.waker();
            thread::spawn(move || {
                for path in roots {
                    if !path.join(".git").exists() {
                        if send.send(path).is_err() {
                            return;
                        }
                        wake.wake();
                    }
                }
            });
        }
    }
    pub fn poll_validation(&mut self, ui: &mut Ui<'_>, current: &mut State) {
        // Pending tab clicks and close confirmations refer to tab indices.
        if self.close.is_some() || self.next.is_some() || current.tab_target().is_some() {
            return;
        }
        while let Some(rx) = &self.validation {
            match rx.try_recv() {
                Ok(path) => {
                    if let Some(i) = self.index_of(current, &path)
                        && i != self.active
                        && self.at(current, i).restoring()
                    {
                        self.remove(current, i);
                        ui.toast("已跳过不可用的仓库");
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => self.validation = None,
            }
        }
    }
    pub fn scopes(&self, current: &State) -> Vec<(PathBuf, Scope)> {
        self.other
            .iter()
            .chain(std::iter::once(current))
            .filter(|s| s.repo.scope != current.settings.scope())
            .map(|s| (s.repo.root.clone(), s.repo.scope.clone()))
            .collect()
    }

    pub fn drafts(&self, current: &State) -> usize {
        self.workspaces
            .items
            .iter()
            .map(|w| w.drafts.len())
            .sum::<usize>()
            + self.active_drafts(current)
    }
    fn active_drafts(&self, current: &State) -> usize {
        self.other
            .iter()
            .chain(std::iter::once(current))
            .filter(|s| s.has_draft())
            .count()
    }
    fn at<'a>(&'a self, current: &'a State, i: usize) -> &'a State {
        match i.cmp(&self.active) {
            std::cmp::Ordering::Equal => current,
            std::cmp::Ordering::Less => &self.other[i],
            std::cmp::Ordering::Greater => &self.other[i - 1],
        }
    }
    fn switch(&mut self, current: &mut State, to: usize) {
        if self.active != to {
            let next = self
                .other
                .remove(if to < self.active { to } else { to - 1 });
            current.park();
            let previous = std::mem::replace(current, next);
            current.preload_bytes = 0;
            let position = if to < self.active {
                self.active - 1
            } else {
                self.active
            };
            self.other.insert(position, previous);
            self.active = to;
            self.workspaces.changed = true;
            self.trim_cache(current.settings.cached_tabs);
        }
    }
    fn trim_cache(&mut self, limit: usize) {
        let mut cached: Vec<_> = self
            .other
            .iter_mut()
            .filter(|s| s.preload_bytes == 0 && !s.suspended() && !s.restoring())
            .collect();
        cached.sort_unstable_by_key(|s| std::cmp::Reverse(s.last_used));
        // Visited tabs have a separate ceiling. Warming a new tab must
        // never force an eviction from the recently used list.
        let mut remaining = 32 * 1024 * 1024;
        for (i, tab) in cached.into_iter().enumerate() {
            if i >= limit || tab.parked_bytes > remaining {
                tab.suspend();
            } else {
                remaining -= tab.parked_bytes;
            }
        }
    }
    pub fn apply_settings(
        &mut self,
        current: &mut State,
        settings: Arc<Settings>,
        identity_changed: bool,
    ) {
        let old = &current.settings;
        let reload_repo =
            identity_changed || old.git_path != settings.git_path || old.page != settings.page;
        let reload = reload_repo
            || old.context != settings.context
            || old.ignore_space != settings.ignore_space;
        if old.git_path != settings.git_path {
            self.library.invalidate();
        }
        if reload || old != &settings {
            self.preload = preload::Queue::default();
        }
        if reload || old.preload != settings.preload || old.preload_mib != settings.preload_mib {
            for tab in &mut self.other {
                if tab.preload_bytes > 0 {
                    tab.replace_tab(State::restored_tab(
                        tab.repo.root.clone(),
                        current.settings.clone(),
                    ));
                } else if reload && !tab.restoring() {
                    tab.suspend();
                }
            }
        }
        if settings.preload && self.other.iter().any(State::restoring) {
            self.preload.schedule();
        }
        for tab in &mut self.other {
            tab.apply_settings(settings.clone());
        }
        self.trim_cache(settings.cached_tabs);
        current.apply_settings(settings);
        if reload_repo
            || (reload
                && current
                    .conflict
                    .as_ref()
                    .is_none_or(|e| e.preview.blocks.is_empty()))
        {
            current.refresh();
        }
    }
    // Warm tabs display their own content immediately. For a cold tab retain
    // the current workspace and its title until the target has been verified.
    fn activate(&mut self, current: &mut State, to: usize, closing: bool) {
        if self.closing_active && to == self.active {
            return;
        }
        if current
            .tab_target()
            .is_some_and(|p| *p == self.at(current, to).repo.root)
        {
            return;
        }
        let closing = closing || self.closing_active;
        current.cancel_tab();
        let target = self.at(current, to);
        let warm = !target.suspended() && !target.restoring();
        let load = TabLoad {
            preload_budget: None,
            root: target.repo.root.clone(),
            scope: target.repo.scope.clone(),
            preview: target
                .selected
                .as_ref()
                .zip(target.selected_file())
                .filter(|((src, _), _)| !matches!(src, Source::History { .. }))
                .map(|((src, _), f)| (src.clone(), f.clone())),
        };
        self.closing_active = closing && !warm;
        if warm {
            let previous = self.active;
            self.switch(current, to);
            if closing {
                self.remove(current, previous);
            }
        }
        if let Some(task) = self.preload.take(&load.root) {
            current.adopt_tab(task);
        } else {
            current.request(Job::Tab(Box::new(load)));
        }
    }
    pub fn loaded(&mut self, current: &mut State, result: TabResult, ui: &mut Ui<'_>) {
        let close_previous = std::mem::take(&mut self.closing_active);
        let Some(to) = self.index_of(current, &result.root) else {
            return;
        };
        match result.data {
            Ok(data) => {
                let previous = self.active;
                self.switch(current, to);
                if close_previous {
                    self.remove(current, previous);
                }
                match data {
                    TabData::Prepared(tab) => {
                        current.replace_tab(*tab);
                        current.preload_bytes = 0;
                    }
                    TabData::Refresh { repo, preview } => {
                        current.finish_tab(*repo, preview.map(|v| *v));
                    }
                }
                self.library.remember(&current.repo);
            }
            Err(error) if error == git::PRELOAD_FULL => {
                // A user can take over a background read just as it exhausts
                // its budget. Retry in the foreground without dropping the tab.
                self.activate(current, to, close_previous);
            }
            Err(_) if self.at(current, to).restoring() => {
                ui.toast(format_args!(
                    "无法恢复仓库「{}」，已跳过",
                    self.at(current, to).repo.name()
                ));
                self.remove(current, to);
                if close_previous {
                    self.remove(current, self.active);
                }
            }
            Err(error) => {
                if to == self.active {
                    current.suspend();
                }
                current.error = format!(
                    "无法读取仓库「{}」。{error}",
                    self.at(current, to).repo.name()
                );
                ui.open_dialog("error");
            }
        }
        ui.request_repaint();
    }
    pub fn open(&mut self, current: &mut State, repo: Repo) {
        self.workspaces.changed = true;
        self.preload.cancel(&repo.root);
        if current.ready() {
            if let Some(i) = self.index_of(current, &repo.root) {
                self.switch(current, i);
                self.library.remember(&repo);
                current.reopen(repo);
                return;
            }
            current.park();
            let next = State::new(current.settings.clone());
            self.other
                .insert(self.active, std::mem::replace(current, next));
            self.trim_cache(current.settings.cached_tabs);
            self.active = self.other.len();
        }
        self.library.remember(&repo);
        current.install(repo, Focus::New);
    }
    pub(super) fn index_of(&self, current: &State, path: &std::path::Path) -> Option<usize> {
        (0..=self.other.len()).find(|&i| library::same_path(&self.at(current, i).repo.root, path))
    }
    pub fn panel(&mut self, ui: &mut Ui<'_>, current: &mut State, docked: bool) {
        if let Some(path) = self.library.show(ui, current, &self.other, docked) {
            self.open_recent(current, path);
        }
    }
    pub fn open_recent(&mut self, current: &mut State, path: PathBuf) {
        if let Some(i) = self.index_of(current, &path) {
            self.next = Some(i);
            return;
        }
        current.open_path(path);
    }
    pub fn skip_unavailable(&mut self, current: &mut State) {
        self.workspaces.changed = true;
        if self.other.is_empty() {
            *current = State::new(current.settings.clone());
        } else {
            self.active = self.active.min(self.other.len() - 1);
            *current = self.other.remove(self.active);
            current.preload_bytes = 0;
            if !current.restoring() {
                current.refresh();
            }
        }
    }
    fn remove(&mut self, current: &mut State, i: usize) {
        self.workspaces.changed = true;
        if i != self.active {
            let removed = self.other.remove(if i < self.active { i } else { i - 1 });
            self.preload.cancel(&removed.repo.root);
            if i < self.active {
                self.active -= 1;
            }
        } else if self.other.is_empty() {
            *current = State::new(current.settings.clone());
        } else {
            let to = if i < self.other.len() { i + 1 } else { i - 1 };
            self.activate(current, to, true);
        }
    }
    pub fn finish(&mut self, ui: &mut Ui<'_>, current: &mut State) {
        if current.close_tab {
            current.close_tab = false;
            self.close = Some(self.active);
        }
        if (!current.locked() || current.tab_target().is_some())
            && let Some(to) = self.next.take()
            && (to != self.active || current.tab_target().is_some())
        {
            if current.conflict_dirty() {
                current.leave = Some(state::Leave::Tab(to));
                return;
            }
            self.activate(current, to, false);
            ui.request_repaint();
        }
        if let Some(i) = self.close {
            if i == self.active && current.conflict_dirty() {
                self.close = None;
                current.leave = Some(state::Leave::Close);
                return;
            }
            let target = self.at(current, i);
            if !target.has_draft() {
                self.close = None;
                self.remove(current, i);
                ui.request_repaint();
                return;
            }
            if !ui.is_dialog_open("close-tab") {
                ui.open_dialog("close-tab");
            }
            let mut confirmed = false;
            ui.dialog("close-tab").title("关闭仓库").children(|ui| {
                ui.text(format_args!(
                    "{} 的提交说明草稿尚未保存，关闭后将丢失。工作区文件会保留。",
                    target.repo.name()
                ))
                .w_fill();
                confirmed = dialogs::buttons(ui, "close-tab", "关闭仓库", false);
            });
            if !ui.is_dialog_open("close-tab") {
                self.close = None;
            }
            if confirmed {
                self.close = None;
                self.remove(current, i);
                ui.request_repaint();
            }
        }
    }
    pub fn strip(&mut self, ui: &mut Ui<'_>, current: &mut State) {
        let palette = colors(ui);
        const INSET: f32 = 9.;
        let space = ui.window_size().0 - 100. - workspaces::WIDTH;
        let mut moved = None;
        let mut recolor = None;
        let count = self.other.len() + usize::from(current.ready());
        let visible = ((space / 138.) as usize).max(1).min(count);
        let first = ui.local(
            (
                "first-tab",
                self.workspaces.active,
                &current.repo.root,
                count,
                visible,
            ),
            || (self.active + 1).saturating_sub(visible),
        );
        let width = (space / visible.max(1) as f32).min(204.);
        ui.row()
            .h(TAB_HEIGHT)
            .w_fill()
            .px(INSET)
            .gap(4)
            .bg(palette.header)
            .children(|ui| {
                self.workspaces
                    .button(ui, current.locked() || current.picking_folder);
                let (_, strip) = ui
                    .row()
                    .size((width * visible as f32 - 4.).max(0.), 28)
                    .self_end()
                    .children_with_response(|_| {});
                let released = ui.input().released && !ui.input().cancel;
                if !ui.is_dragging() && !released {
                    self.dragged = None;
                }
                let range = first..first + visible;
                let (from, position) = match (&self.dragged, ui.pointer()) {
                    (Some(root), Some((x, _))) => (
                        self.index_of(current, root).filter(|i| range.contains(i)),
                        ((x - strip.rect().x - self.grab_x) / width)
                            .clamp(0., visible.saturating_sub(1) as f32),
                    ),
                    _ => (None, 0.),
                };
                let to = position.round() as usize;
                if let Some(i) = from
                    && released
                {
                    moved = Some((i, first + to));
                }
                let others = range.filter(|&i| Some(i) != from);
                let spring = cpui::Spring::critically_damped().frequency(40.);
                for (n, i) in others.chain(from).enumerate() {
                    let active = i == self.active;
                    let repo = &self.at(current, i).repo;
                    let loading = current.tab_target().is_some_and(|p| p == &repo.root);
                    let held = Some(i) == from;
                    let key = (self.workspaces.active, first, count, &repo.root);
                    let offset = match held {
                        true => ui.snap_spring(key, position),
                        false => ui.spring_with(
                            key,
                            (n + usize::from(from.is_some() && n >= to)) as f32,
                            spring,
                        ),
                    };
                    let color = self.library.tab_color(&repo.root);
                    let (background, icon) = match (color, active) {
                        (Some(c), true) => (
                            c.mix(palette.background, 0.76),
                            match palette.dark {
                                true => c.mix(WHITE, 0.55),
                                false => c,
                            },
                        ),
                        (Some(c), false) => (c, WHITE),
                        (None, true) => (palette.panel, palette.blue),
                        (None, false) => (palette.header.mix(WHITE, 0.10), WHITE),
                    };
                    let (close, tab) = ui.key(&repo.root, |ui| {
                        ui.row()
                            .absolute()
                            .left(INSET + workspaces::WIDTH + offset * width)
                            .bottom(0)
                            .size(width - 4., 28)
                            .px(7)
                            .gap(3)
                            .bg(background)
                            .rounded_t(4)
                            .when(held, |r| r.shadow_md())
                            .children_with_response(|ui| {
                                tab_contents(ui, repo, active, loading, icon)
                            })
                    });
                    ui.context_menu(&tab).children(|ui| {
                        ui.menu_label("标签颜色");
                        for (name, rgb) in TAB_COLORS {
                            let mut theme = ui.theme();
                            theme.foreground = Color::hex(rgb);
                            let mark = match color == Some(theme.foreground) {
                                true => I::Check,
                                false => I::Circle,
                            };
                            if palette.dark {
                                theme.foreground = theme.foreground.mix(WHITE, 0.45);
                            }
                            if ui.with_theme(theme, |ui| ui.menu_item(name).icon(mark).clicked()) {
                                recolor = Some((repo.root.clone(), Some(rgb)));
                            }
                        }
                        ui.menu_separator();
                        if ui
                            .menu_item("恢复默认颜色")
                            .disabled(color.is_none())
                            .clicked()
                        {
                            recolor = Some((repo.root.clone(), None));
                        }
                    });
                    if !held && ui.drag_source(&tab, || ()) {
                        self.dragged = Some(repo.root.clone());
                    }
                    if tab.pressed()
                        && ui.input().pressed
                        && let Some((x, _)) = ui.pointer()
                    {
                        self.grab_x = x - tab.rect().x;
                    }
                    if tab.clicked() {
                        self.next = Some(i);
                    }
                    if close && !current.locked() {
                        self.close = Some(i);
                    }
                }
                let (_, add) = ui
                    .row()
                    .size(24, 24)
                    .center()
                    .rounded(3)
                    .hover(|s| s.bg(colors::LIGHT.blue))
                    .children_with_response(|ui| {
                        ui.icon(I::Plus).size(18).text_color(WHITE);
                    });
                if add.clicked() && !current.locked() {
                    chrome::browse(ui, current);
                }
                #[cfg(not(target_os = "macos"))]
                self.library
                    .toggle_button(ui, I::ChevronDown, "快速打开仓库");
                #[cfg(target_os = "macos")]
                self.library.toggle_button(ui, I::Menu, "本地仓库");
            });
        if let Some((root, color)) = recolor {
            if let Err(error) = self.library.set_tab_color(root, color) {
                ui.toast(format_args!("无法保存标签颜色。{error}"));
            }
            ui.request_repaint();
        }
        if let Some((from, to)) = moved
            && from != to
            && self.close.is_none()
            && self.next.is_none()
        {
            self.workspaces.changed = true;
            if from == self.active {
                self.active = to;
                ui.request_repaint();
                return;
            }
            let tab = self.other.remove(from - usize::from(from > self.active));
            self.active -= usize::from(from < self.active);
            self.active += usize::from(to <= self.active);
            self.other.insert(to - usize::from(to > self.active), tab);
            ui.request_repaint();
        }
    }
}

fn tab_contents(ui: &mut Ui<'_>, repo: &Repo, active: bool, loading: bool, icon: Color) -> bool {
    let palette = colors(ui);
    let color = if active { palette.ink } else { WHITE };
    ui.row().fill().gap(7).children(|ui| {
        if loading {
            ui.spinner().size(15).aria_label("更新仓库");
        } else {
            ui.icon(I::FolderOpen).size(15).text_color(icon);
        }
        ui.text(repo.name())
            .font_semibold()
            .text_color(color)
            .w_fill()
            .when(cfg!(target_os = "macos"), |t| {
                t.tooltip(repo.root.display())
            })
            .truncate();
        let behind = repo.status.behind;
        if behind > 0 {
            ui.row()
                .h(17)
                .px(5)
                .gap(1)
                .rounded(9)
                .bg(Color::hex(0xc93546))
                .text_color(WHITE)
                .center()
                .children(|ui| {
                    ui.icon(I::ArrowDown).size(12);
                    ui.text(behind)
                        .aria_label(format_args!("可拉取 {behind} 个提交"))
                        .tooltip(format_args!("可拉取 {behind} 个提交"))
                        .text_size(11)
                        .tabular_nums(true)
                        .font_bold();
                });
        }
    });
    let (_, close) = ui
        .row()
        .size(18, 18)
        .center()
        .rounded(3)
        .hover(|r| {
            r.bg(if active {
                palette.line
            } else {
                colors::LIGHT.blue
            })
        })
        .children_with_response(|ui| {
            ui.icon(I::Close).size(13).text_color(color);
        });
    close.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_tabs_respect_both_count_and_retained_size() {
        let mut current = State::default();
        let mut tabs = Tabs::startup(library::Library::default(), &mut current, &mut None);
        for size in [18, 18, 4] {
            let mut tab = State::default();
            tab.last_used =
                current.last_used + std::time::Duration::from_secs(tabs.other.len() as u64);
            tab.parked_bytes = size * 1024 * 1024;
            tab.draft = "saved in memory".into();
            tabs.other.push(tab);
        }
        tabs.trim_cache(3);
        assert!(tabs.other[0].suspended());
        assert!(!tabs.other[1].suspended());
        assert!(!tabs.other[2].suspended());
        tabs.trim_cache(1);
        assert!(tabs.other[1].suspended());
        assert!(!tabs.other[2].suspended());
        assert_eq!(tabs.drafts(&current), 3);
    }
}
