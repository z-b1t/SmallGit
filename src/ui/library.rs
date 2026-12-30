use super::*;
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    fs,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

pub const WIDTH: f32 = 354.;
const DOCK_MIN: f32 = WIDTH + 910.;

pub use git::same_path;

use git::StatusSummary as Summary;

struct Entry {
    root: PathBuf,
    name: String,
    search: String,
    status: Option<Summary>,
    unavailable: bool,
    refreshed: Option<Instant>,
}
impl Entry {
    fn new(root: PathBuf) -> Self {
        let name = root
            .file_name()
            .unwrap_or(root.as_os_str())
            .to_string_lossy()
            .into_owned();
        let search = normalize(&root.to_string_lossy());
        Self {
            root,
            name,
            search,
            status: None,
            unavailable: false,
            refreshed: None,
        }
    }
    fn rank(&self, query: &str) -> Option<u8> {
        let name = self.search.rsplit('/').next().unwrap();
        if name == query || self.search == query {
            return Some(0);
        }
        if name.starts_with(query) {
            return Some(1);
        }
        if name.contains(query) {
            return Some(2);
        }
        let fuzzy = |text: &str| {
            let mut chars = text.chars();
            query.chars().all(|ch| chars.any(|c| c == ch))
        };
        if fuzzy(name) {
            return Some(3);
        }
        if self.search.contains(query) {
            return Some(4);
        }
        fuzzy(&self.search).then_some(5)
    }
    // Keep the last directory names visible when two repositories share a long prefix.
    fn display_path(&self) -> String {
        let path = self.root.to_string_lossy();
        let budget = if self
            .status
            .as_ref()
            .is_some_and(|s| s.branch.chars().count() > 8)
        {
            24
        } else {
            32
        };
        let weight = |c: char| if c.is_ascii() { 1 } else { 2 };
        if path.chars().map(weight).sum::<usize>() <= budget {
            return path.into_owned();
        }
        let mut left = budget - 4;
        let mut start = path.len();
        for (i, c) in path.char_indices().rev() {
            if weight(c) > left {
                break;
            }
            left -= weight(c);
            start = i;
        }
        let prefix = if path.as_bytes().get(1) == Some(&b':') {
            &path[..2]
        } else {
            ""
        };
        format!("{prefix}…{}", &path[start..])
    }
}

fn normalize(text: &str) -> String {
    text.trim().replace('\\', "/").to_lowercase()
}

type ScanResult = (PathBuf, Option<Summary>);

struct Scan {
    started: Instant,
    cancel: Arc<AtomicBool>,
    pending: HashSet<PathBuf>,
    order: VecDeque<PathBuf>,
    running: usize,
    send: mpsc::Sender<ScanResult>,
    receive: mpsc::Receiver<ScanResult>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct QuickOpen {
    query: String,
    row: usize,
    matches: Vec<(u8, usize)>,
}

pub struct Library {
    file: Option<PathBuf>,
    entries: Vec<Entry>,
    tab_colors: BTreeMap<PathBuf, u32>,
    pub visible: bool,
    pinned: bool,
    quick: QuickOpen,
    query: String,
    focus: bool,
    scan: Option<Scan>,
    sorted: Vec<usize>,
    filter: Option<String>,
    matches: Vec<usize>,
    save_error: bool,
}

impl Default for Library {
    fn default() -> Self {
        let file = if cfg!(test) {
            None
        } else {
            std::env::var_os("LOCALAPPDATA")
                .map(|base| data_dir(Path::new(&base)).join("recent.txt"))
        };
        Self::load(file)
    }
}

pub(super) fn data_dir(base: &Path) -> PathBuf {
    let dir = base.join("SmallGit");
    let legacy = base.join("GitTools");
    if dir.exists() || !legacy.is_dir() {
        return dir;
    }

    // Publish the three files together so a failed import can be retried on startup.
    let import = || -> std::io::Result<()> {
        let staging = tempfile::tempdir_in(base)?;
        for name in ["recent.txt", "settings.toml", "tabs.txt"] {
            let source = legacy.join(name);
            if source.try_exists()? {
                fs::copy(source, staging.path().join(name))?;
            }
        }
        fs::rename(staging.path(), &dir)
    };
    if import().is_ok() || dir.is_dir() {
        dir
    } else {
        legacy
    }
}

pub fn save_records(path: &Path, contents: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temp, contents)?;
    fs::rename(temp, path)
}

impl Library {
    pub fn settings_file(&self) -> Option<PathBuf> {
        self.file
            .as_ref()
            .map(|file| file.with_file_name("settings.toml"))
    }

    pub fn workspaces_file(&self) -> Option<PathBuf> {
        self.file
            .as_ref()
            .map(|file| file.with_file_name("workspaces.toml"))
    }

    pub fn load(file: Option<PathBuf>) -> Self {
        let tab_colors = file
            .as_ref()
            .and_then(|p| fs::read_to_string(p.with_file_name("tab-colors.toml")).ok())
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default();
        let mut seen = HashSet::new();
        let raw = file
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .unwrap_or_default();
        let entries = raw
            .trim_start_matches('\u{feff}')
            .lines()
            .filter(|s| !s.trim().is_empty() && Path::new(s).is_absolute())
            .filter(|s| {
                seen.insert(if cfg!(windows) {
                    normalize(s)
                } else {
                    s.to_string()
                })
            })
            .map(|s| Entry::new(PathBuf::from(s)))
            .collect();
        Self {
            file,
            entries,
            tab_colors,
            visible: false,
            pinned: false,
            quick: QuickOpen::default(),
            query: String::new(),
            focus: false,
            scan: None,
            sorted: Vec::new(),
            matches: Vec::new(),
            filter: None,
            save_error: false,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn recent(&self) -> impl Iterator<Item = &PathBuf> {
        self.entries.iter().map(|e| &e.root)
    }
    pub fn tab_color(&self, root: &Path) -> Option<Color> {
        self.tab_colors.get(root).copied().map(Color::hex)
    }
    pub fn set_tab_color(&mut self, root: PathBuf, color: Option<u32>) -> std::io::Result<()> {
        match color {
            Some(rgb) => self.tab_colors.insert(root, rgb),
            None => self.tab_colors.remove(&root),
        };
        let Some(file) = &self.file else {
            return Ok(());
        };
        let data = toml::to_string(&self.tab_colors).map_err(std::io::Error::other)?;
        save_records(&file.with_file_name("tab-colors.toml"), &data)
    }
    fn save(&mut self) {
        let Some(path) = self.file.as_ref() else {
            return;
        };
        let records = self
            .recent()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\n");
        self.save_error = save_records(path, &records).is_err();
    }
    pub fn remember(&mut self, repo: &Repo) {
        let old = self
            .entries
            .iter()
            .position(|e| same_path(&e.root, &repo.root));
        if old != Some(0) {
            let entry = old
                .map(|i| self.entries.remove(i))
                .unwrap_or_else(|| Entry::new(repo.root.clone()));
            self.entries.insert(0, entry);
            self.sorted.clear();
            self.save();
        }
        self.update(repo);
    }
    pub fn forget(&mut self, path: &Path) {
        if let Some(i) = self.entries.iter().position(|e| same_path(&e.root, path)) {
            self.remove(i);
        }
    }
    fn remove(&mut self, i: usize) {
        let removed = self.entries.remove(i);
        if let Some(scan) = &mut self.scan {
            scan.pending.remove(&removed.root);
        }
        self.sorted.clear();
        self.filter = None;
        self.save();
    }
    pub fn update(&mut self, repo: &Repo) {
        if let Some(e) = self
            .entries
            .iter_mut()
            .find(|e| same_path(&e.root, &repo.root))
        {
            e.status = Some(Summary::from_status(&repo.status));
            e.unavailable = false;
            e.refreshed = Some(Instant::now());
        }
    }
    pub fn open_search(&mut self, ui: &mut Ui<'_>) {
        if !self.docked(ui.window_size().0) {
            self.hide();
        }
        self.quick = QuickOpen {
            matches: (0..self.entries.len()).map(|i| (0, i)).collect(),
            ..Default::default()
        };
        ui.open_dialog("quick-open");
    }
    pub fn quick_open(&mut self, ui: &mut Ui<'_>, current: &Path) -> Option<PathBuf> {
        let quick = &mut self.quick;
        let mut selected = None;
        dialogs::panel(ui, "quick-open", "快速跳转到仓库", 560., |ui| {
            let up = ui.take_key(Key::Up);
            let down = ui.take_key(Key::Down);
            let input = ui
                .text_input(&mut quick.query)
                .icon(I::Search)
                .placeholder("搜索仓库名称或路径")
                .clearable()
                .autofocus()
                .w_fill()
                .response();
            if input.changed() {
                let query = normalize(&quick.query);
                quick.row = 0;
                quick.matches = self
                    .entries
                    .iter()
                    .enumerate()
                    .filter_map(|(i, e)| Some((e.rank(&query)?, i)))
                    .collect();
                quick.matches.sort_unstable();
            }
            let count = quick.matches.len();
            if count == 0 {
                ui.text(match self.entries.is_empty() {
                    true => "还没有打开过仓库",
                    false => "未找到匹配的仓库",
                })
                .muted();
                return;
            }
            if up {
                quick.row = quick.row.saturating_sub(1);
            }
            if down {
                quick.row = (quick.row + 1).min(count - 1);
            }
            if input.submitted() {
                selected = Some(quick.row);
            }
            let palette = colors(ui);
            let list = ui
                .list(count)
                .row_height(44)
                .h(44 * count.min(7) as u32)
                .show(|ui, row| {
                    let entry = &self.entries[quick.matches[row].1];
                    let (_, item) = ui
                        .row()
                        .fill()
                        .px(9)
                        .gap(9)
                        .rounded(3)
                        .when(row == quick.row, |r| {
                            r.bg(palette.shade(0xdcecff, 0x27476d))
                        })
                        .when(row != quick.row, |r| r.hover(|r| r.bg(palette.hover)))
                        .children_with_response(|ui| {
                            ui.icon(I::Folder).size(17).text_color(palette.blue);
                            ui.column().w_fill().gap(2).children(|ui| {
                                ui.text(&entry.name).font_semibold().w_fill().truncate();
                                ui.text(entry.root.display())
                                    .text_size(12)
                                    .muted()
                                    .w_fill()
                                    .truncate();
                            });
                            if same_path(current, &entry.root) {
                                ui.text("当前").text_size(12).text_color(palette.blue);
                            }
                        });
                    ui.tooltip(&item, entry.root.display());
                    if item.clicked() {
                        selected = Some(row);
                    }
                });
            if up || down || input.changed() {
                ui.scroll_to_row(&list, quick.row);
            }
            ui.text("↑ ↓ 选择     Enter 跳转     Esc 关闭")
                .text_size(12)
                .muted();
        });
        let row = selected?;
        ui.close_dialog("quick-open");
        Some(self.entries[quick.matches[row].1].root.clone())
    }
    pub fn toggle(&mut self) {
        if self.visible {
            self.hide();
            return;
        }
        self.visible = true;
        self.focus = true;
        self.start_scan(false);
        self.query.clear();
    }
    pub fn hide(&mut self) {
        self.visible = false;
        self.scan = None;
    }
    pub fn docked(&self, width: f32) -> bool {
        self.visible && self.pinned && width >= DOCK_MIN
    }
    pub fn toggle_button(&mut self, ui: &mut Ui<'_>, icon: I, name: &str) {
        let mut t = ui.theme();
        t.foreground = WHITE;
        t.muted = colors::LIGHT.blue;
        t.control_height = 24.;
        t.spacing = 0.;
        ui.with_theme(t, |ui| {
            if ui
                .button("")
                .aria_label(name)
                .icon(icon)
                .ghost()
                .w(26)
                .clicked()
            {
                self.toggle();
            }
        });
    }
    pub fn invalidate(&mut self) {
        self.scan = None;
        for entry in &mut self.entries {
            entry.refreshed = None;
        }
        if self.visible {
            self.start_scan(true);
        }
    }
    fn start_scan(&mut self, force: bool) {
        let order: VecDeque<_> = self
            .entries
            .iter()
            .filter(|e| {
                force
                    || e.refreshed
                        .is_none_or(|t| t.elapsed() >= Duration::from_secs(10))
            })
            .map(|e| e.root.clone())
            .collect();
        let (send, receive) = mpsc::channel();
        self.scan = Some(Scan {
            started: Instant::now(),
            cancel: Arc::default(),
            pending: order.iter().cloned().collect(),
            order,
            running: 0,
            send,
            receive,
        });
    }

    fn collect_summaries(&mut self, active: &Path) {
        let Some(scan) = &mut self.scan else { return };
        for (path, summary) in scan.receive.try_iter() {
            scan.running -= 1;
            if !same_path(&path, active)
                && let Some(e) = self.entries.iter_mut().find(|e| e.root == path)
                && e.refreshed.is_none_or(|t| t < scan.started)
            {
                e.unavailable = summary.is_none();
                e.status = summary;
                e.refreshed = Some(Instant::now());
            }
        }
    }

    // Fill a bounded number of slots, giving rows currently on screen priority
    // over the recent-project order as the user scrolls or types a search.
    fn summaries(
        &mut self,
        ui: &mut Ui<'_>,
        active: &Path,
        visible: &[usize],
        settings: &Arc<Settings>,
    ) {
        let Some(scan) = &mut self.scan else { return };
        let mut priority = visible.iter().map(|&i| &self.entries[i].root);
        while scan.running < 3 {
            let path = if let Some(path) = priority.find(|p| scan.pending.remove(*p)) {
                path.clone()
            } else if let Some(path) = scan.order.pop_front() {
                if !scan.pending.remove(&path) {
                    continue;
                }
                path
            } else {
                break;
            };
            if same_path(&path, active) {
                continue;
            }
            scan.running += 1;
            let send = scan.send.clone();
            let cancel = scan.cancel.clone();
            let settings = settings.clone();
            let wake = ui.waker();
            thread::spawn(move || {
                let git = Git {
                    settings,
                    root: path.clone(),
                    cancel,
                    local_only: false,
                };
                let summary = if path.join(".git").exists() {
                    git.summary().ok()
                } else {
                    None
                };
                if send.send((path, summary)).is_ok() {
                    wake.wake();
                }
            });
        }
        if scan.running == 0 {
            self.scan = None;
        }
    }
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        current: &mut State,
        other: &[State],
        docked: bool,
    ) -> Option<PathBuf> {
        let palette = colors(ui);
        self.collect_summaries(&current.repo.root);
        let mut visible = Vec::new();
        let mut open = None;
        let mut remove = None;
        let wide = ui.window_size().0 >= DOCK_MIN;
        ui.row().w(WIDTH).h_fill().bg(palette.panel).children(|ui| {
            ui.column().w(1).h_fill().bg(palette.line).children(|_| {});
            ui.column().fill().px(12).py(10).gap(9).children(|ui| {
                ui.row().w_fill().h(32).gap(3).children(|ui| {
                    ui.text("本地仓库").font_semibold().text_size(21);
                    ui.row()
                        .ml(5)
                        .px(7)
                        .h(19)
                        .bg(palette.hover)
                        .rounded(9)
                        .center()
                        .children(|ui| {
                            ui.text(self.entries.len())
                                .text_color(palette.blue)
                                .text_size(12);
                        });
                    ui.spacer();
                    if ui
                        .button("")
                        .aria_label("刷新仓库列表")
                        .icon(I::Refresh)
                        .small()
                        .ghost()
                        .clicked()
                    {
                        self.start_scan(true);
                        current.refresh();
                        ui.request_repaint();
                    }
                    if wide
                        && ui
                            .button("")
                            .aria_label(if docked {
                                "取消固定"
                            } else {
                                "固定仓库面板"
                            })
                            .icon(if docked { I::PinOff } else { I::Pin })
                            .small()
                            .ghost()
                            .clicked()
                    {
                        self.pinned = !self.pinned;
                        ui.request_repaint();
                    }
                    if ui
                        .button("")
                        .aria_label("关闭仓库面板")
                        .icon(I::Close)
                        .small()
                        .ghost()
                        .clicked()
                    {
                        self.hide();
                    }
                });
                let response = ui
                    .text_input(&mut self.query)
                    .icon(I::Search)
                    .clearable()
                    .placeholder("搜索仓库名称或路径")
                    .w_fill()
                    .response();
                if self.focus {
                    ui.focus(&response);
                    self.focus = false;
                }
                let query = normalize(&self.query);
                if self.sorted.len() != self.entries.len() {
                    self.sorted = (0..self.entries.len()).collect();
                    self.sorted
                        .sort_by_cached_key(|&i| self.entries[i].name.to_lowercase());
                    self.filter = None;
                }
                if self.filter.as_ref() != Some(&query) {
                    self.matches = self
                        .sorted
                        .iter()
                        .copied()
                        .filter(|&i| self.entries[i].search.contains(&query))
                        .collect();
                    self.filter = Some(query.clone());
                }
                let matches = &self.matches;
                if ui.key_pressed_on(&response, Key::Enter)
                    && let Some(&i) = matches.first()
                {
                    open = Some(self.entries[i].root.clone());
                }
                if self.save_error {
                    ui.text("无法保存仓库列表，请检查本地配置目录的写入权限。")
                        .w_fill()
                        .text_color(palette.red);
                }
                if matches.is_empty() {
                    center(
                        ui,
                        if self.entries.is_empty() {
                            "打开过的仓库会保存在这里"
                        } else {
                            "未找到匹配的仓库"
                        },
                    );
                } else {
                    ui.key(&query, |ui| {
                        ui.list(matches.len())
                            .row_height(54)
                            .fill()
                            .show(|ui, row| {
                                let i = matches[row];
                                if self.scan.is_some() {
                                    visible.push(i);
                                }
                                let entry = &self.entries[i];
                                let active = same_path(&current.repo.root, &entry.root);
                                let opened = active
                                    || other.iter().any(|s| same_path(&s.repo.root, &entry.root));
                                let (_, r) = ui
                                    .row()
                                    .fill()
                                    .px(7)
                                    .gap(9)
                                    .rounded(4)
                                    .bg(if active {
                                        palette.shade(0xdcecff, 0x27476d)
                                    } else {
                                        palette.panel
                                    })
                                    .hover(|u| u.bg(palette.hover))
                                    .children_with_response(|ui| {
                                        repository(ui, entry, active, opened);
                                    });
                                if r.clicked() {
                                    open = Some(entry.root.clone());
                                }
                                ui.context_menu(&r).children(|ui| {
                                    if ui
                                        .menu_item(if opened {
                                            "切换到仓库"
                                        } else {
                                            "打开仓库"
                                        })
                                        .clicked()
                                    {
                                        open = Some(entry.root.clone());
                                    }
                                    if ui.menu_item("复制仓库路径").clicked() {
                                        ui.copy_text(entry.root.display());
                                    }
                                    if ui.menu_item("从列表移除").disabled(opened).clicked() {
                                        remove = Some(i);
                                    }
                                });
                            });
                    });
                }
                rule(ui);
                if ui
                    .button("打开其他仓库…")
                    .icon(I::FolderPlus)
                    .outline()
                    .w_fill()
                    .clicked()
                {
                    if !docked {
                        self.hide();
                    }
                    chrome::browse(ui, current);
                }
            });
        });
        self.summaries(ui, &current.repo.root, &visible, &current.settings);
        if let Some(i) = remove {
            self.remove(i);
        }
        if open.is_some() && !docked {
            self.hide();
        }
        open
    }
}

fn repository(ui: &mut Ui<'_>, entry: &Entry, active: bool, opened: bool) {
    let palette = colors(ui);
    ui.row()
        .size(27, 27)
        .center()
        .rounded(14)
        .bg(if active {
            colors::LIGHT.blue
        } else {
            Color::hex(0x439bd3)
        })
        .children(|ui| {
            ui.icon(if opened { I::FolderOpen } else { I::Folder })
                .size(17)
                .text_color(WHITE);
        });
    ui.column().w_fill().gap(3).children(|ui| {
        ui.row().w_fill().gap(5).h(18).children(|ui| {
            ui.text(&entry.name)
                .font_semibold()
                .text_color(if active { palette.blue } else { palette.ink })
                .w_fill()
                .truncate();
            if let Some(info) = &entry.status {
                for (value, icon, color) in [
                    (info.changes, I::Edit, palette.shade(0xc67b00, 0xffbb59)),
                    (info.untracked, I::Help, palette.violet),
                    (info.ahead, I::ArrowUp, palette.teal),
                    (info.behind, I::ArrowDown, palette.blue),
                ] {
                    if value != 0 {
                        ui.row().gap(2).text_color(color).children(|ui| {
                            ui.icon(icon).size(12);
                            ui.text(value).text_size(11);
                        });
                    }
                }
            }
            if active {
                ui.icon(I::Check).size(14).text_color(palette.blue);
            } else if opened {
                ui.text("已打开").text_size(11).text_color(palette.muted);
            }
        });
        ui.row().w_fill().gap(6).h(18).children(|ui| {
            if let Some(info) = &entry.status {
                ui.row()
                    .bg(palette.shade(0xe2edfc, 0x293e5a))
                    .px(4)
                    .h(17)
                    .rounded(3)
                    .gap(3)
                    .text_color(palette.blue)
                    .children(|ui| {
                        ui.icon(I::GitBranch).size(12);
                        ui.text(&info.branch)
                            .text_size(11)
                            .when(active && !info.detached, |t| t.font_bold())
                            .when(info.branch.chars().count() > 13, |t| t.w(88).truncate());
                    });
            } else if entry.unavailable {
                ui.text("暂不可用").text_size(11).text_color(palette.red);
            }
            ui.text(entry.display_path())
                .text_color(palette.muted)
                .text_size(11)
                .w_fill()
                .truncate();
        });
    });
}
