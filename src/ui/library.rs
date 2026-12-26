use super::*;
use std::{
    collections::HashSet,
    fs,
    path::Path,
    sync::mpsc::{self, Receiver},
    thread,
};

pub const WIDTH: f32 = 354.;
const DOCK_MIN: f32 = WIDTH + 910.;

pub fn same_path(a: &Path, b: &Path) -> bool {
    a == b
        || (cfg!(windows)
            && a.components().count() == b.components().count()
            && a.components()
                .zip(b.components())
                .all(|(x, y)| x.as_os_str().eq_ignore_ascii_case(y.as_os_str())))
}

struct Summary {
    branch: String,
    changes: usize,
    untracked: usize,
    ahead: usize,
    behind: usize,
}
impl Summary {
    fn from_status(status: &git::Status) -> Self {
        let tracked = status
            .work
            .iter()
            .chain(&status.staged)
            .filter(|f| f.code != '?')
            .map(|f| &f.path)
            .collect::<HashSet<_>>();
        Self {
            branch: status.head.label(),
            changes: tracked.len(),
            untracked: status.work.iter().filter(|f| f.code == '?').count(),
            ahead: status.ahead,
            behind: status.behind,
        }
    }
}

struct Entry {
    root: PathBuf,
    name: String,
    search: String,
    status: Option<Summary>,
    unavailable: bool,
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
        }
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

pub struct Library {
    file: Option<PathBuf>,
    entries: Vec<Entry>,
    pub visible: bool,
    pinned: bool,
    query: String,
    focus: bool,
    scan: bool,
    receiving: Option<Receiver<(PathBuf, Option<Summary>)>>,
    save_error: bool,
}

impl Default for Library {
    fn default() -> Self {
        let file = if cfg!(test) {
            None
        } else {
            std::env::var_os("LOCALAPPDATA")
                .map(|base| PathBuf::from(base).join("GitTools/recent.txt"))
        };
        Self::load(file)
    }
}

impl Library {
    pub fn load(file: Option<PathBuf>) -> Self {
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
            visible: false,
            pinned: false,
            query: String::new(),
            focus: false,
            scan: false,
            receiving: None,
            save_error: false,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn recent(&self) -> impl Iterator<Item = &PathBuf> {
        self.entries.iter().map(|e| &e.root)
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
        let result = (|| -> std::io::Result<()> {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let temp = path.with_extension(format!("{}.tmp", std::process::id()));
            fs::write(&temp, records)?;
            fs::rename(temp, path)
        })();
        self.save_error = result.is_err();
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
            self.save();
        }
        self.update(repo);
    }
    pub fn update(&mut self, repo: &Repo) {
        if let Some(e) = self
            .entries
            .iter_mut()
            .find(|e| same_path(&e.root, &repo.root))
        {
            e.status = Some(Summary::from_status(&repo.status));
            e.unavailable = false;
        }
    }
    pub fn toggle(&mut self) {
        if self.visible {
            self.hide();
            return;
        }
        self.visible = true;
        self.focus = true;
        self.scan = true;
        self.query.clear();
    }
    pub fn hide(&mut self) {
        self.visible = false;
        self.receiving = None;
    }
    pub fn docked(&self, width: f32) -> bool {
        self.visible && self.pinned && width >= DOCK_MIN
    }
    pub fn toggle_button(&mut self, ui: &mut Ui<'_>, icon: I, name: &str) {
        let mut t = ui.theme();
        t.foreground = WHITE;
        t.muted = BLUE;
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
    // Read local status sequentially off the UI thread. A slow repository must
    // not delay a search or a click, and hidden panels stop accepting results.
    fn summaries(&mut self, ui: &mut Ui<'_>, active: &Path) {
        if self.scan {
            self.scan = false;
            let roots = self
                .recent()
                .filter(|p| !same_path(p, active))
                .cloned()
                .collect::<Vec<_>>();
            let (send, receive) = mpsc::channel();
            self.receiving = Some(receive);
            let wake = ui.waker();
            thread::spawn(move || {
                for path in roots {
                    let summary = if path.join(".git").exists() {
                        Git::new(path.clone())
                            .status()
                            .ok()
                            .map(|s| Summary::from_status(&s))
                    } else {
                        None
                    };
                    if send.send((path, summary)).is_err() {
                        break;
                    }
                    wake.wake();
                }
            });
        }
        if let Some(rx) = &self.receiving {
            for (path, summary) in rx.try_iter() {
                if !same_path(&path, active)
                    && let Some(e) = self.entries.iter_mut().find(|e| e.root == path)
                {
                    e.unavailable = summary.is_none();
                    e.status = summary;
                }
            }
        }
    }
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        current: &mut State,
        other: &[State],
        docked: bool,
    ) -> Option<PathBuf> {
        self.summaries(ui, &current.repo.root);
        let mut open = None;
        let mut remove = None;
        let wide = ui.window_size().0 >= DOCK_MIN;
        ui.row().w(WIDTH).h_fill().bg(PANEL).children(|ui| {
            ui.column().w(1).h_fill().bg(LINE).children(|_| {});
            ui.column().fill().px(12).py(10).gap(9).children(|ui| {
                ui.row().w_fill().h(32).gap(3).children(|ui| {
                    ui.text("本地仓库").font_semibold().text_size(21);
                    ui.row()
                        .ml(5)
                        .px(7)
                        .h(19)
                        .bg(HOVER)
                        .rounded(9)
                        .center()
                        .children(|ui| {
                            ui.text(self.entries.len()).text_color(BLUE).text_size(12);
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
                        self.scan = true;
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
                let mut matches = self
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.search.contains(&query))
                    .map(|(i, _)| i)
                    .collect::<Vec<_>>();
                matches.sort_by_cached_key(|&i| self.entries[i].name.to_lowercase());
                if ui.key_pressed_on(&response, Key::Enter)
                    && let Some(&i) = matches.first()
                {
                    open = Some(self.entries[i].root.clone());
                }
                if self.save_error {
                    ui.text("无法保存仓库列表，请检查本地配置目录的写入权限。")
                        .w_fill()
                        .text_color(RED);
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
                                    .bg(if active { Color::hex(0xdcecff) } else { PANEL })
                                    .hover(|u| u.bg(HOVER))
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
        if let Some(i) = remove {
            self.entries.remove(i);
            self.save();
        }
        if open.is_some() && !docked {
            self.hide();
        }
        open
    }
}

fn repository(ui: &mut Ui<'_>, entry: &Entry, active: bool, opened: bool) {
    ui.row()
        .size(27, 27)
        .center()
        .rounded(14)
        .bg(if active { BLUE } else { Color::hex(0x439bd3) })
        .children(|ui| {
            ui.icon(if opened { I::FolderOpen } else { I::Folder })
                .size(17)
                .text_color(WHITE);
        });
    ui.column().w_fill().gap(3).children(|ui| {
        ui.row().w_fill().gap(5).h(18).children(|ui| {
            ui.text(&entry.name)
                .font_semibold()
                .text_color(if active { BLUE } else { INK })
                .w_fill()
                .truncate();
            if let Some(info) = &entry.status {
                for (value, icon, color) in [
                    (info.changes, I::Edit, Color::hex(0xc67b00)),
                    (info.untracked, I::Help, VIOLET),
                    (info.ahead, I::ArrowUp, TEAL),
                    (info.behind, I::ArrowDown, BLUE),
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
                ui.icon(I::Check).size(14).text_color(BLUE);
            } else if opened {
                ui.text("已打开").text_size(11).text_color(MUTED);
            }
        });
        ui.row().w_fill().gap(6).h(18).children(|ui| {
            if let Some(info) = &entry.status {
                ui.row()
                    .bg(Color::hex(0xe2edfc))
                    .px(4)
                    .h(17)
                    .rounded(3)
                    .gap(3)
                    .text_color(BLUE)
                    .children(|ui| {
                        ui.icon(I::GitBranch).size(12);
                        if info.branch.chars().count() > 13 {
                            ui.text(&info.branch).text_size(11).w(88).truncate();
                        } else {
                            ui.text(&info.branch).text_size(11);
                        }
                    });
            } else if entry.unavailable {
                ui.text("暂不可用").text_size(11).text_color(RED);
            }
            ui.text(entry.display_path())
                .text_color(MUTED)
                .text_size(11)
                .w_fill()
                .truncate();
        });
    });
}
