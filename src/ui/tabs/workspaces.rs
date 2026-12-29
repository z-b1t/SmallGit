use super::*;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, io, path::Path};

const BUTTON_WIDTH: f32 = 120.;
pub(super) const WIDTH: f32 = BUTTON_WIDTH + 16.;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Workspace {
    name: String,
    pub roots: Vec<PathBuf>,
    pub active: usize,
    #[serde(skip)]
    pub drafts: HashMap<PathBuf, String>,
    #[serde(skip)]
    pub skipped: usize,
}

impl Workspace {
    fn title(&self) -> &str {
        match self.name.as_str() {
            "" => "未命名工作区",
            name => name,
        }
    }

    fn normalize(&mut self) {
        let selected = std::mem::take(&mut self.active);
        for (i, root) in std::mem::take(&mut self.roots).into_iter().enumerate() {
            if !root.is_absolute() {
                self.skipped += 1;
                continue;
            }
            #[cfg(target_os = "macos")]
            let root = root.canonicalize().unwrap_or(root);
            let index = self
                .roots
                .iter()
                .position(|p| library::same_path(p, &root))
                .unwrap_or_else(|| {
                    self.roots.push(root);
                    self.roots.len() - 1
                });
            if i == selected {
                self.active = index;
            }
        }
        self.set_default_name();
    }

    fn set_default_name(&mut self) {
        if self.name.is_empty()
            && let Some(name) = self.roots.first().and_then(|root| root.file_name())
        {
            self.name = name.to_string_lossy().into_owned();
        }
    }
}

#[derive(Serialize, Deserialize)]
pub(in crate::ui) struct Workspaces {
    pub(super) active: usize,
    pub(super) items: Vec<Workspace>,
    #[serde(skip)]
    pub(super) changed: bool,
    #[serde(skip)]
    pub(in crate::ui) next: Option<usize>,
    #[serde(skip)]
    name: String,
    #[serde(skip)]
    load_error: Option<String>,
}

impl Default for Workspaces {
    fn default() -> Self {
        Self {
            active: 0,
            items: vec![Workspace::default()],
            changed: false,
            next: None,
            name: String::new(),
            load_error: None,
        }
    }
}

impl Workspaces {
    fn read(file: &Path) -> io::Result<Self> {
        match fs::read_to_string(file) {
            Ok(text) => {
                toml::from_str(text.trim_start_matches('\u{feff}')).map_err(io::Error::other)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let mut groups = Self::default();
                let workspace = groups.current_mut();
                let legacy = file.with_file_name("tabs.txt");
                if legacy.try_exists()? {
                    let text = fs::read_to_string(legacy)?;
                    let mut lines = text.trim_start_matches('\u{feff}').lines();
                    workspace.active = lines.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                    workspace.roots = lines.map(PathBuf::from).collect();
                }
                Ok(groups)
            }
            Err(e) => Err(e),
        }
    }

    pub fn load(file: &Path) -> Self {
        let mut groups = Self::read(file).unwrap_or_else(|e| Self {
            load_error: Some(e.to_string()),
            ..Self::default()
        });
        if groups.items.is_empty() {
            groups.items.push(Workspace::default());
        }
        groups.active = groups.active.min(groups.items.len() - 1);
        for item in &mut groups.items {
            item.normalize();
        }
        groups
    }

    fn current(&self) -> &Workspace {
        &self.items[self.active]
    }

    pub(super) fn current_mut(&mut self) -> &mut Workspace {
        &mut self.items[self.active]
    }

    pub(super) fn button(&mut self, ui: &mut Ui<'_>, locked: bool) {
        let palette = colors(ui);
        let (_, trigger) = ui
            .row()
            .size(BUTTON_WIDTH, 26)
            .px(6)
            .gap(5)
            .rounded(5)
            .bg(palette.header.mix(Color::hex(0), 0.32))
            .border(1, Color::hex(0x83afeb))
            .hover(|r| r.bg(colors::LIGHT.blue))
            .disabled(locked)
            .children_with_response(|ui| {
                ui.icon(I::Modules).size(16).text_color(WHITE);
                let name = match self.current().name.as_str() {
                    "" => "未命名",
                    name => name,
                };
                ui.text(name)
                    .aria_label("切换工作区")
                    .font_semibold()
                    .text_color(WHITE)
                    .w_fill()
                    .truncate()
                    .tooltip(self.current().title());
                ui.icon(I::ChevronDown).size(15).text_color(WHITE);
            });
        ui.column()
            .w(1)
            .h(18)
            .ml(3)
            .mr(4)
            .bg(WHITE.alpha(0.35))
            .children(|_| {});
        ui.dropdown_menu(&trigger).children(|ui| {
            ui.menu_label("切换工作区");
            for (i, item) in self.items.iter().enumerate() {
                let icon = match i == self.active {
                    true => I::Check,
                    false => I::Modules,
                };
                if ui
                    .menu_item(format_args!(
                        "{}    {} 个仓库",
                        item.title(),
                        item.roots.len()
                    ))
                    .icon(icon)
                    .clicked()
                    && i != self.active
                {
                    self.next = Some(i);
                }
            }
            ui.menu_separator();
            if ui.menu_item("新建工作区").icon(I::Plus).clicked() {
                self.next = Some(self.items.len());
            }
            if ui.menu_item("重命名当前工作区…").icon(I::Edit).clicked() {
                self.name = self.current().name.clone();
                ui.open_dialog("rename-workspace");
            }
            if ui.menu_item("删除当前工作区…").icon(I::Trash).clicked() {
                ui.open_dialog("delete-workspace");
            }
        });
    }
}

impl Tabs {
    pub fn has_worktree_draft(&self, path: &Path) -> bool {
        self.other
            .iter()
            .any(|s| library::same_path(&s.repo.root, path) && s.has_draft())
            || self
                .workspaces
                .items
                .iter()
                .any(|w| w.drafts.keys().any(|p| library::same_path(p, path)))
    }

    pub fn forget_worktree(&mut self, current: &mut State, path: &Path) {
        if let Some(i) = self.index_of(current, path)
            && i != self.active
        {
            self.remove(current, i);
        }
        for workspace in &mut self.workspaces.items {
            if let Some(i) = workspace
                .roots
                .iter()
                .position(|p| library::same_path(p, path))
            {
                let removed = workspace.roots.remove(i);
                workspace.drafts.remove(&removed);
                if i < workspace.active || workspace.active == workspace.roots.len() {
                    workspace.active = workspace.active.saturating_sub(1);
                }
                self.workspaces.changed = true;
            }
        }
        self.library.forget(path);
    }

    fn capture(&mut self, current: &State) {
        let mut roots = Vec::new();
        let mut active = 0;
        if current.ready() {
            // A confirmed close can still be waiting for the replacement tab to load.
            let selected = current
                .tab_target()
                .and_then(|root| self.index_of(current, root))
                .unwrap_or(self.active);
            active = selected - usize::from(self.closing_active && selected > self.active);
            for i in 0..=self.other.len() {
                if self.closing_active && i == self.active {
                    continue;
                }
                roots.push(self.at(current, i).repo.root.clone());
            }
        }
        let item = self.workspaces.current_mut();
        item.active = active;
        item.roots = roots;
        item.set_default_name();
    }

    pub fn save(&mut self, current: &State) -> io::Result<()> {
        self.workspaces.changed = false;
        self.capture(current);
        let Some(file) = self.library.workspaces_file() else {
            return Ok(());
        };
        if let Some(error) = &self.workspaces.load_error {
            return Err(io::Error::other(error.clone()));
        }
        let contents = toml::to_string(&self.workspaces).map_err(io::Error::other)?;
        library::save_records(&file, &contents)
    }

    fn switch_workspace(&mut self, current: &mut State, next: usize, ui: &mut Ui<'_>) {
        self.capture(current);
        self.workspaces.current_mut().drafts = self
            .other
            .iter()
            .chain(std::iter::once(&*current))
            .filter(|s| s.has_draft())
            .map(|s| (s.repo.root.clone(), s.draft.clone()))
            .collect();
        if next == self.workspaces.items.len() {
            self.workspaces.items.push(Workspace::default());
        }
        self.workspaces.active = next;
        self.restore_workspace(current, ui);
    }

    fn restore_workspace(&mut self, current: &mut State, ui: &mut Ui<'_>) {
        current.cancel_preview();
        *current = State::new(current.settings.clone());
        self.other.clear();
        self.active = 0;
        self.dragged = None;
        self.validation = None;
        self.preload = preload::Queue::default();
        self.workspaces.changed = true;
        self.restore(current, None, ui);
    }

    pub fn finish_workspace(&mut self, ui: &mut Ui<'_>, current: &mut State) {
        if let Some(next) = self.workspaces.next.take()
            && !current.locked()
        {
            if current.conflict_dirty() {
                current.leave = Some(state::Leave::Workspace(next));
                return;
            }
            self.switch_workspace(current, next, ui);
        }
        ui.dialog("rename-workspace")
            .title("重命名工作区")
            .children(|ui| {
                ui.text_input(&mut self.workspaces.name)
                    .w_fill()
                    .placeholder("工作区名称")
                    .autofocus();
                let name = self.workspaces.name.trim();
                if dialogs::buttons(ui, "rename-workspace", "确定", name.is_empty()) {
                    self.workspaces.current_mut().name = name.to_owned();
                    self.workspaces.changed = true;
                }
            });
        ui.dialog("delete-workspace")
            .title("删除工作区")
            .children(|ui| {
                ui.text(format_args!(
                    "删除工作区「{}」？本地仓库和文件会保留。",
                    self.workspaces.current().title()
                ))
                .w_fill();
                let drafts = self.active_drafts(current);
                if drafts > 0 {
                    ui.text(format_args!("该工作区的 {drafts} 份提交说明草稿将丢失。"))
                        .w_fill();
                }
                if current.conflict_dirty() {
                    ui.text("请先保存或重置当前冲突文件。");
                }
                if dialogs::buttons(
                    ui,
                    "delete-workspace",
                    "删除",
                    current.locked() || current.conflict_dirty(),
                ) {
                    let groups = &mut self.workspaces;
                    groups.items.remove(groups.active);
                    if groups.items.is_empty() {
                        groups.items.push(Workspace::default());
                    }
                    groups.active = groups.active.min(groups.items.len() - 1);
                    self.restore_workspace(current, ui);
                }
            });
        if !self.workspaces.changed {
            return;
        }
        if let Err(e) = self.save(current) {
            ui.toast(format_args!("无法保存工作区。{e}"));
        }
        ui.request_repaint();
    }
}
