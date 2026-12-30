use super::*;
use cpui::{Font, Rect, Sizing, TextDirection};
use std::sync::Arc;

pub(super) mod conflict;
mod split;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(super) enum DiffMode {
    #[default]
    Unified,
    Split,
}

impl DiffMode {
    pub(super) fn toggle(&mut self, ui: &mut Ui<'_>) {
        let (icon, label, next) = match self {
            Self::Unified => (I::SingleColumn, "切换到双栏预览", Self::Split),
            Self::Split => (I::SplitView, "切换到单栏预览", Self::Unified),
        };
        if ui
            .button(label)
            .icon(icon)
            .icon_only()
            .small()
            .ghost()
            .tooltip(label)
            .clicked()
        {
            *self = next;
        }
    }
}

#[derive(Default)]
pub struct Details {
    pub info: git::CommitDetails,
    index: FileIndex,
    search: String,
    searching: bool,
    by_path: bool,
    short_paths: bool,
}

#[derive(Default)]
pub struct FileIndex {
    unfiltered: Option<Arc<FileView>>,
    by_path: bool,
    query: String,
    view: Arc<FileView>,
}

#[derive(Default)]
pub struct FileView {
    pub rows: Vec<usize>,
    pub included: Vec<bool>,
    conflicts: Vec<usize>,
}

impl FileIndex {
    fn sort(order: &mut [usize], files: &[File], by_path: bool) {
        if by_path {
            order.sort_by(|&a, &b| files[a].path.cmp(&files[b].path));
        } else {
            order.sort_by_key(|&i| match files[i].code {
                'U' => 0,
                'M' => 1,
                'A' => 2,
                'D' => 3,
                '?' => 5,
                _ => 4,
            });
        }
    }
    fn ready(&self, len: usize, query: &str, by_path: bool) -> bool {
        self.view.included.len() == len && self.query == query && self.by_path == by_path
    }
    pub(super) fn view(&mut self, files: &[File], search: &str, by_path: bool) -> Arc<FileView> {
        let query = search.trim().to_lowercase();
        if self.ready(files.len(), &query, by_path) {
            return self.view.clone();
        }
        let same_order = self.view.included.len() == files.len() && self.by_path == by_path;
        if !same_order {
            self.unfiltered = None;
        } else if query.is_empty()
            && let Some(all) = &self.unfiltered
        {
            self.query.clear();
            self.view = all.clone();
            return all.clone();
        }
        // Narrowing a query can only remove rows. Reuse their existing
        // order. When the sort changes, filter first and sort only matches.
        let candidates = if same_order && query.contains(&self.query) {
            Some(&self.view)
        } else {
            self.unfiltered.as_ref()
        };
        let mut view = FileView {
            included: vec![false; files.len()],
            ..Default::default()
        };
        // Keep a single scratch buffer instead of a lowercase copy of each
        // path. Non-ASCII names and renames use the same label as the UI.
        let mut scratch = String::new();
        let include = |i: usize| {
            let f = &files[i];
            let matches = if query.is_empty() {
                true
            } else if f.old.is_none() && f.path.is_ascii() {
                scratch.clear();
                scratch.push_str(&f.path);
                scratch.make_ascii_lowercase();
                scratch.contains(&query)
            } else {
                f.search_label().contains(&query)
            };
            if matches {
                view.included[i] = true;
                view.rows.push(i);
                if files[i].code == 'U' {
                    view.conflicts.push(i);
                }
            }
        };
        if let Some(previous) = candidates {
            previous.rows.iter().copied().for_each(include);
        } else {
            (0..files.len()).for_each(include);
            Self::sort(&mut view.rows, files, by_path);
        }
        self.query = query;
        self.by_path = by_path;
        self.view = Arc::new(view);
        if self.query.is_empty() {
            self.unfiltered = Some(self.view.clone());
        }
        self.view.clone()
    }
}
pub const ASYNC_FILES: usize = 16_384;
pub type PendingViews = std::sync::mpsc::Receiver<[FileIndex; 2]>;

impl State {
    // Only one job per snapshot. While it runs we coalesce changes to the
    // latest query and never expose stale results to the staging buttons.
    pub fn prepare_views(&mut self, ui: &mut Ui<'_>) -> bool {
        use std::sync::mpsc;
        if let Some(rx) = &self.pending_views {
            match rx.try_recv() {
                Ok(indices) => self.indices = indices,
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(mpsc::TryRecvError::Disconnected) => self.indices = Default::default(),
            }
            self.pending_views = None;
        }
        let status = &self.repo.status;
        let sizes = [status.work.len(), status.staged.len()];
        if sizes.iter().sum::<usize>() < ASYNC_FILES {
            return true;
        }
        let query = self.editor.search.trim().to_lowercase();
        let by_path = self.editor.by_path;
        if self
            .indices
            .iter()
            .zip(sizes)
            .all(|(index, len)| index.ready(len, &query, by_path))
        {
            if self.selected.is_none() && !self.busy() {
                for (i, source) in [Source::Work, Source::Index].into_iter().enumerate() {
                    if let Some(&n) = self.indices[i].view.rows.first() {
                        self.choose(source, n);
                        break;
                    }
                }
            }
            return true;
        }
        let status = status.clone();
        let (tx, rx) = mpsc::channel();
        self.pending_views = Some(rx);
        let mut indices = std::mem::take(&mut self.indices);
        let wake = ui.waker();
        std::thread::spawn(move || {
            indices[0].view(&status.work, &query, by_path);
            indices[1].view(&status.staged, &query, by_path);
            if tx.send(indices).is_ok() {
                wake.wake();
            }
        });
        false
    }
    pub fn file_view(&mut self, source: &Source) -> Arc<FileView> {
        let (cache, files) = match source {
            Source::Work => (&mut self.indices[0], &self.repo.status.work),
            Source::Index => (&mut self.indices[1], &self.repo.status.staged),
            Source::History { .. } => {
                return self.details.index.view(
                    &self.files,
                    &self.details.search,
                    self.details.by_path,
                );
            }
        };
        cache.view(files, &self.editor.search, self.editor.by_path)
    }
}

fn status_style(code: char) -> Color {
    match code {
        'A' => colors::LIGHT.teal,
        '?' => colors::LIGHT.violet,
        'U' | 'D' => colors::LIGHT.red,
        'R' | 'C' => colors::LIGHT.blue,
        _ => Color::hex(0xb66b00),
    }
}
pub(super) fn badge(ui: &mut Ui<'_>, code: char) {
    let (color, icon) = match code {
        'M' => (Color::hex(0xffa900), I::Edit),
        'D' => (colors::LIGHT.red, I::Minus),
        'A' => (colors::LIGHT.teal, I::Plus),
        '?' => (Color::hex(0x6750c8), I::Help),
        'R' | 'C' => (colors::LIGHT.blue, I::ArrowRight),
        _ => (status_style(code), I::FileDiff),
    };
    ui.row()
        .size(14, 14)
        .center()
        .bg(color)
        .rounded(3)
        .children(|ui| {
            if matches!(code, '?' | 'U') {
                ui.text(code).text_size(12).font_bold().text_color(WHITE);
            } else {
                ui.icon(icon).size(12).text_color(WHITE);
            }
        });
}

fn stage_button(ui: &mut Ui<'_>, file: &File, add: bool, label: &str) -> bool {
    let palette = colors(ui);
    let mut theme = ui.theme();
    theme.control_height_sm = 16.;
    theme.font_size_sm = 13.;
    theme.radius = 3.;
    theme.foreground = palette.shade(0x666666, 0xc0cede);
    theme.muted = palette.background;
    ui.row()
        .bg(palette.shade(0xeeeeee, 0x303f53))
        .rounded(3)
        .children(|ui| {
            ui.with_theme(theme, |ui| {
                ui.button(format_args!("{label} {}", file.path))
                    .icon(if add { I::Plus } else { I::Minus })
                    .icon_only()
                    .tooltip(label)
                    .small()
                    .ghost()
                    .clicked()
            })
        })
}

fn batch(ui: &mut Ui<'_>, s: &mut State, src: &Source, view: &FileView, chosen: Option<usize>) {
    let add = *src == Source::Work;
    let labels = if add {
        ["暂存所有", "暂存所选"]
    } else {
        ["取消所有暂存", "取消选定暂存"]
    };
    for (i, label) in labels.into_iter().enumerate() {
        let selected = |n: &usize| {
            i == 0 || chosen == Some(*n) || (chosen.is_some() && s.editor.marked.contains(n))
        };
        let enabled = if i == 0 {
            !view.rows.is_empty() && view.conflicts.is_empty()
        } else {
            chosen.is_some_and(|n| view.included.get(n) == Some(&true))
                && !view.conflicts.iter().any(selected)
        };
        if ui
            .button(label)
            .small()
            .outline()
            .disabled(!enabled)
            .clicked()
        {
            let files = view
                .rows
                .iter()
                .filter(|n| selected(n))
                .map(|&n| s.list(src)[n].clone())
                .collect();
            s.request(Job::Write(Action::StageMany { files, add }));
        }
    }
}
fn conflict_menu(
    ui: &mut Ui<'_>,
    status: &Arc<git::Status>,
    file: &File,
    external: &mut Option<external::Open>,
) -> Option<git::ConflictOp> {
    use git::ConflictOp::*;
    let mut choice = None;
    ui.submenu("解决冲突").children(|ui| {
        let stages = status.unmerged.get(&file.path).filter(|v| v.supported());
        let active = file.code == 'U' && stages.is_some();
        if ui.menu_item("打开外部合并工具").disabled(!active).clicked() {
            *external = Some(external::Open::Conflict(status.clone(), file.path.clone()));
        }
        ui.menu_separator();
        for op in [Ours, Theirs, Remerge, Resolve, Unresolve] {
            if op == Remerge {
                ui.menu_separator();
            }
            let enabled = match op {
                Unresolve => status.resolved.contains_key(&file.path),
                Remerge => active && stages.is_some_and(git::Stages::both_sides),
                _ => active,
            };
            if ui.menu_item(op.label()).disabled(!enabled).clicked() {
                choice = Some(op);
            }
        }
    });
    choice
}

pub(super) fn open_submodule(ui: &mut Ui<'_>, s: &mut State, path: PathBuf) {
    if !path.join(".git").exists() {
        ui.toast("本地没有可打开的子仓库，请先初始化子模块。");
        return;
    }
    s.open_path(path);
}

fn section(ui: &mut Ui<'_>, s: &mut State, source: Source) {
    let palette = colors(ui);
    let count = s.list(&source).len();
    let editable = !matches!(source, Source::History { .. });
    let chosen = s
        .selected
        .as_ref()
        .and_then(|(src, i)| (*src == source).then_some(*i));
    let view = s.file_view(&source);
    let visible = &view.rows;
    let rows = visible.len();
    let add = source == Source::Work;
    if editable {
        let title = match source {
            Source::Index => "已暂存文件",
            _ => "未暂存文件",
        };
        ui.row()
            .w_fill()
            .h(28)
            .px(5)
            .gap(7)
            .bg(palette.bar)
            .children(|ui| {
                ui.text(format_args!("{title}  （{rows} 文件）"))
                    .text_size(12)
                    .font_bold()
                    .w_fill()
                    .truncate();
                batch(ui, s, &source, &view, chosen);
            });
        rule(ui);
    }
    if rows == 0 {
        match (count, editable) {
            (0, true) => ui.column().fill().bg(palette.background).children(|_| {}),
            (0, false) if s.busy() && s.tab_target().is_none() => center(ui, "正在读取…"),
            (0, false) => center(ui, "该提交未更改文件"),
            _ => center(ui, "没有匹配的文件"),
        }
        return;
    }
    let mut clicked = None;
    let mut stage = None;
    let mut conflict = None;
    let mut discard = None;
    let mut reverse = None;
    let mut open_repo = None;
    let mut external = None;
    let list = ui.list(rows).row_height(24).fill();
    let list = match editable {
        true => list,
        false => list.scrollbar(cpui::Scrollbar::Auto).scrollbar_gutter(),
    };
    list.show(|ui, row| {
        let i = visible[row];
        let f = &s.list(&source)[i];
        let selected =
            chosen == Some(i) || editable && chosen.is_some() && s.editor.marked.contains(&i);
        ui.row()
            .fill()
            .pl(10)
            .pr(6)
            .gap(4)
            .bg(match (editable, selected) {
                (_, false) => palette.background,
                (true, true) => palette.shade(0xeeeeee, 0x303f53),
                (false, true) => palette.shade(0xcbe8f6, 0x244d68),
            })
            .when(!editable && selected, |r| {
                r.px(3).border(1, Color::hex(0x26a0da))
            })
            .when(!selected, |r| r.hover(|t| t.bg(palette.hover)))
            .children(|ui| {
                let (_, r) = ui.key(f, |ui| {
                    ui.row()
                        .fill()
                        .gap(8)
                        .when(!editable && selected, |r| {
                            r.pl(7)
                                .my(2)
                                .border(1, Color::hex(0x777777))
                                .border_dotted()
                        })
                        .children_with_response(|ui| {
                            badge(ui, f.code);
                            let short = match editable {
                                true => s.editor.short_paths,
                                false => s.details.short_paths,
                            };
                            let name = match short {
                                true => f.path.rsplit('/').next().unwrap_or(&f.path).to_owned(),
                                false => f.label(),
                            };
                            ui.text(name).w_fill().truncate().text_size(13);
                        })
                });
                if r.clicked() {
                    clicked = Some(i);
                }
                let action = match (f.code, add) {
                    ('U', _) => "标记冲突已解决…",
                    (_, true) => "暂存文件",
                    (_, false) => "取消暂存",
                };
                ui.context_menu(&r).children(|ui| {
                    if f.submodule && f.code != 'D' && ui.menu_item("打开子仓库").clicked() {
                        open_repo = Some(s.repo.root.join(&f.path));
                    }
                    if ui.menu_item("查看差异").icon(I::FileCode).clicked() {
                        clicked = Some(i);
                    }
                    if !editable
                        && !f.submodule
                        && ui.menu_item("回滚整个文件…").icon(I::Undo).clicked()
                    {
                        reverse = Some(f.clone());
                    }
                    if ui
                        .menu_item("在资源管理器里打开")
                        .disabled(f.code == 'D')
                        .clicked()
                    {
                        external = Some(external::Open::Reveal(f.path.clone()));
                    }
                    if editable && f.code != 'U' {
                        if ui
                            .menu_item(action)
                            .icon(match add {
                                true => I::Plus,
                                false => I::Minus,
                            })
                            .clicked()
                        {
                            stage = Some(i);
                        }
                        if f.can_remove()
                            && ui
                                .menu_item("移除（Remove）…")
                                .icon(I::Trash)
                                .danger()
                                .clicked()
                        {
                            discard = Some(i);
                        }
                        if add
                            && f.can_discard()
                            && ui
                                .menu_item("丢弃未暂存修改…")
                                .icon(I::Undo)
                                .danger()
                                .clicked()
                        {
                            discard = Some(i);
                        }
                    }
                    ui.menu_separator();
                    if editable
                        && !f.submodule
                        && f.code != 'D'
                        && ui.menu_item("用外部编辑器打开").clicked()
                    {
                        external = Some(external::Open::Editor(Some(f.path.clone())));
                    }
                    if !f.submodule && f.code != 'U' && ui.menu_item("用外部工具比较").clicked()
                    {
                        external = Some(external::Open::Compare(source.clone(), f.clone()));
                    }
                    if editable
                        && let Some(op) = conflict_menu(ui, &s.repo.status, f, &mut external)
                    {
                        conflict = Some((f.path.clone(), op));
                    }
                    ui.menu_separator();
                    if ui.menu_item("复制相对路径").icon(I::Copy).clicked() {
                        ui.copy_text(&f.path);
                    }
                    if ui.menu_item("复制完整路径").clicked() {
                        ui.copy_text(s.repo.root.join(&f.path).display());
                    }
                });
                if editable && stage_button(ui, f, add, action) {
                    stage = Some(i);
                }
            });
    });
    if let Some(i) = stage
        && s.list(&source)[i].code == 'U'
    {
        conflict = Some((s.list(&source)[i].path.clone(), git::ConflictOp::Resolve));
    }
    if let Some(file) = reverse {
        s.forms.reverse = Some(Action::Reverse {
            source,
            file,
            hunk: None,
        });
        ui.open_dialog("reverse");
        return;
    }
    if let Some(path) = open_repo {
        open_submodule(ui, s, path);
        return;
    }
    if let Some(tool) = external {
        external::open(ui, s, tool);
    } else if let Some((path, op)) = conflict {
        if op == git::ConflictOp::Resolve
            && let Some(editor) = &s.conflict
            && editor.preview.path() == path
        {
            if !editor.ready() {
                ui.toast("请先在预览中完成所有冲突块的处理。");
                return;
            }
            if s.conflict_dirty() {
                s.save_conflict(true);
                return;
            }
        }
        s.request(Job::InspectConflict(s.repo.status.clone(), path, op));
    } else if let Some(i) = discard {
        s.request(Job::Inspect(s.list(&source)[i].clone()));
    } else if let Some(i) = stage {
        let f = s.list(&source)[i].clone();
        if !s.conflict_dirty() {
            s.conflict = None;
            s.selected = Some((source, i));
            s.patch = Patch::note("正在更新暂存区…");
        }
        s.request(Job::Write(Action::Stage { file: Some(f), add }));
    } else if let Some(i) = clicked {
        if editable
            && let Some(prior) = chosen
            && (ui.input().command || ui.input().shift)
        {
            let mut marked = s.editor.marked.clone();
            marked.insert(prior);
            let mut next = i;
            if ui.input().shift {
                let from = visible
                    .iter()
                    .position(|&n| n == s.editor.anchor)
                    .unwrap_or(0);
                let to = visible.iter().position(|&n| n == i).unwrap();
                marked.clear();
                marked.extend(&visible[from.min(to)..=from.max(to)]);
            } else if !marked.insert(i) && marked.len() > 1 {
                marked.remove(&i);
                next = *marked.last().unwrap();
            }
            let anchor = s.editor.anchor;
            s.choose(source, next);
            s.editor.anchor = anchor;
            s.editor.marked = marked;
            return;
        }
        s.choose(source, i);
    }
}

fn commit_info(ui: &mut Ui<'_>, repo: &Repo, commit: &git::Commit, info: &git::CommitDetails) {
    let id = ui
        .rich_text(|t| {
            t.bold("提交  ");
            t.link(
                format_args!("{}  [{}]", commit.oid, &commit.oid[..7]),
                &commit.oid,
            );
        })
        .w_fill()
        .line_height(13)
        .clicked_key();
    let parent = ui
        .rich_text(|t| {
            t.bold("父提交  ");
            for (n, oid) in commit.parents.iter().enumerate() {
                if n > 0 {
                    t.text(", ");
                }
                t.link(&oid[..10], oid);
            }
        })
        .w_fill()
        .line_height(13)
        .clicked_key();
    if let Some(oid) = id.or(parent) {
        ui.copy_text(oid);
        ui.toast("已复制提交 ID");
    }
    let tags = commit
        .labels
        .iter()
        .map(|&n| &repo.refs[n])
        .filter(|r| r.group == 1)
        .map(|r| r.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let author = format!("{} <{}>", commit.author, info.email);
    for (label, value) in [
        ("作者", &author),
        ("日期", &info.date),
        ("提交者", &info.committer),
        ("标签", &tags),
    ] {
        if value.is_empty() {
            continue;
        }
        ui.rich_text::<()>(|t| {
            t.bold(format_args!("{label}  "));
            t.text(value);
        })
        .w_fill()
        .line_height(13)
        .selectable();
    }
}

fn author_icon(ui: &mut Ui<'_>, email: &str) {
    let palette = colors(ui);
    ui.column()
        .size(40, 42)
        .border(1, palette.gutter)
        .center()
        .children(|ui| {
            ui.canvas(36, 36).pointer_events_none().paint(|p| {
                let mut tiles = cpui::Path::new();
                for (i, b) in email.bytes().cycle().take(18).enumerate() {
                    let x = (i % 3) as f32 * 6.;
                    let y = (i / 3) as f32 * 6.;
                    for (left, dx) in [(x, 6.), (36. - x, -6.)] {
                        let top = y + 6. * f32::from(b & 1);
                        let side = left + dx * f32::from((b >> 1) & 1);
                        tiles
                            .move_to(left, top)
                            .line_to(left + dx, top)
                            .line_to(side, 2. * y + 6. - top)
                            .close();
                    }
                }
                p.fill_path(
                    &tiles,
                    cpui::FillRule::NonZero,
                    palette.shade(0x6453da, 0xa197ff),
                );
            });
        });
}

fn commit_files(ui: &mut Ui<'_>, s: &mut State, i: usize) {
    let palette = colors(ui);
    let details = &mut s.details;
    let mut filtered = false;
    ui.row()
        .w_fill()
        .h(28)
        .px(2)
        .gap(2)
        .bg(palette.bar)
        .children(|ui| {
            composer::file_menus(ui, &mut details.by_path, &mut details.short_paths, true);
            if details.searching {
                filtered = ui
                    .text_input(&mut details.search)
                    .w_fill()
                    .small()
                    .clearable()
                    .autofocus()
                    .placeholder("筛选文件")
                    .aria_label("筛选历史文件")
                    .changed();
            }
            if !details.searching {
                ui.text(format_args!("（{} 文件）", s.files.len()))
                    .text_size(12)
                    .w_fill()
                    .truncate();
            }
            let icon = match details.searching {
                true => I::Close,
                false => I::Search,
            };
            if ui
                .button("")
                .icon(icon)
                .aria_label("搜索历史文件")
                .small()
                .ghost()
                .clicked()
            {
                details.searching = !details.searching;
                details.search.clear();
                filtered = true;
            }
        });
    ui.row().w_fill().h(1).bg(palette.divider).children(|_| {});
    let commit = &s.log()[i];
    let info = &s.details.info;
    ui.key(&commit.oid, |ui| {
        ui.scroll().fill().children(|ui| {
            ui.column()
                .w_fill()
                .p(2)
                .gap(0)
                .text_size(12)
                .line_height(13)
                .children(|ui| {
                    ui.row().w_fill().items_start().gap(4).children(|ui| {
                        ui.column().w_fill().gap(0).children(|ui| {
                            commit_info(ui, &s.repo, commit, info);
                        });
                        author_icon(ui, &info.email);
                    });
                    ui.text(&info.message).mt(13).w_fill().selectable();
                });
        });
    });
    ui.row().w_fill().h(1).bg(palette.divider).children(|_| {});
    if let Some(src) = s.history_source() {
        if filtered {
            let view = s.file_view(&src);
            if !s.selected.as_ref().is_some_and(|(_, n)| view.included[*n]) {
                s.selected = None;
                if let Some(&n) = view.rows.first() {
                    s.choose(src.clone(), n);
                }
            }
        }
        ui.key(i, |ui| section(ui, s, src));
    }
}

const CODE_SIZE: f32 = 11.;
const LINE_HEIGHT: f32 = 13.;
const NUMBER_WIDTH: f32 = 30.;
const GUTTER_WIDTH: f32 = NUMBER_WIDTH * 2. + 1.;
const SCROLLBAR: f32 = 14.;

fn hunk_header(
    ui: &mut Ui<'_>,
    file: &File,
    patch: &Patch,
    row: usize,
    gutter: f32,
    source: Option<&Source>,
) -> Option<Action> {
    let palette = colors(ui);
    let divider = |ui: &mut Ui<'_>| {
        if gutter > 0. {
            ui.column()
                .ml(gutter - 1.)
                .w(1)
                .h_fill()
                .bg(palette.divider)
                .children(|_| {});
        }
    };
    if row > 0 {
        let gap = match source {
            Some(Source::History { .. }) => 27,
            _ => 26,
        };
        ui.row().w_fill().h(gap).children(divider);
        ui.row().w_fill().h(1).bg(palette.divider).children(|_| {});
    }
    let action = ui.row().w_fill().h(26).pr(4).gap(4).children(|ui| {
        divider(ui);
        hunk_controls(ui, file, patch, row, source)
    });
    ui.row().w_fill().h(1).bg(palette.divider).children(|_| {});
    action
}

fn hunk_controls(
    ui: &mut Ui<'_>,
    file: &File,
    patch: &Patch,
    row: usize,
    source: Option<&Source>,
) -> Option<Action> {
    let palette = colors(ui);
    let n = patch.headers.partition_point(|&header| header <= row);
    if let Some(source) = source
        && let Some(hunk) = patch.hunk(file, n)
    {
        match source {
            Source::Work if ui.available_width() < 205. => ui.spacer(),
            _ => {
                ui.text(hunk.label())
                    .text_color(palette.gutter)
                    .text_size(11)
                    .w_fill()
                    .truncate();
            }
        }
        if matches!(source, Source::History { .. }) {
            return ui
                .button("回滚区块")
                .w(78)
                .outline()
                .small()
                .clicked()
                .then(|| Action::Reverse {
                    source: source.clone(),
                    file: hunk.file,
                    hunk: Some(n),
                });
        }
        return hunk_actions(ui, &hunk, *source == Source::Index).map(|op| Action::Hunk(op, hunk));
    }
    ui.text(format_args!("块 {n}   {}", patch.lines[row].text))
        .text_size(11)
        .text_color(palette.gutter)
        .w_fill()
        .truncate();
    if source.is_some() {
        ui.text("请按文件操作")
            .text_size(11)
            .text_color(palette.gutter);
    }
    None
}

fn hunk_actions(ui: &mut Ui<'_>, hunk: &git::Hunk, staged: bool) -> Option<git::HunkOp> {
    use git::HunkOp;
    if staged {
        return ui
            .button("取消暂存区块")
            .outline()
            .small()
            .clicked()
            .then_some(HunkOp::Unstage);
    }
    let width = ((ui.available_width() - 8.) * 0.5).floor();
    let stage = ui
        .button("暂存区块")
        .w(width.min(67.))
        .outline()
        .small()
        .clicked();
    if hunk.file.can_discard()
        && ui
            .button("丢弃区块")
            .w(width.min(77.))
            .outline()
            .small()
            .clicked()
    {
        return Some(HunkOp::Discard);
    }
    stage.then_some(HunkOp::Stage)
}

fn diff(ui: &mut Ui<'_>, s: &mut State) {
    let palette = colors(ui);
    let editable = s.commit.is_none();
    let mut mode = s.editor.diff_mode;
    let mut hide_numbers = s.editor.hide_numbers;
    let mut show_spaces = !s.editor.hide_spaces;
    let Some(f) = s.selected_file().cloned() else {
        center(
            ui,
            if s.busy() && s.tab_target().is_none() {
                "正在读取…"
            } else if editable && !s.editor.search.trim().is_empty() {
                "没有匹配的文件"
            } else if s.commit.is_none() {
                "工作区干净，暂无更改"
            } else {
                "没有选中的文件"
            },
        );
        return;
    };
    let merging = editable && f.code == 'U' && !f.submodule;
    let patch = &s.patch;
    if s.settings.ignore_space {
        ui.row()
            .w_fill()
            .h(22)
            .px(8)
            .bg(palette.hover)
            .children(|ui| {
                ui.text(match merging {
                    true => "已忽略空白变化，保留操作仍使用原文。",
                    false => "已忽略空白变化，整文件操作仍包含全部改动。关闭此设置后可操作区块。",
                })
                .text_size(12)
                .text_color(palette.blue)
                .w_fill()
                .truncate();
            });
    }
    let bar = match patch.lines.is_empty() {
        true => 0.,
        false => ui.local("diff-bar", f32::default),
    };
    ui.row()
        .w_fill()
        .h(28)
        .pl(3)
        .pr(4. + bar)
        .gap(6)
        .bg(palette.bar)
        .children(|ui| {
            badge(ui, f.code);
            ui.text(&f.path)
                .w_fill()
                .truncate()
                .text_color(palette.code)
                .text_size(11)
                .selectable();
            if let Some(editor) = &mut s.conflict
                && !editor.preview.blocks.is_empty()
            {
                editor.navigation(ui);
            }
            if !merging
                && mode == DiffMode::Split
                && patch.note.is_empty()
                && ui.available_width() >= 440.
            {
                ui.text(format_args!("+{}", patch.adds))
                    .text_size(11)
                    .text_color(palette.teal);
                ui.text(format_args!("−{}", patch.dels))
                    .text_size(11)
                    .text_color(palette.red);
            }
            mode.toggle(ui);
            let more = ui
                .button("")
                .icon(I::More)
                .ml(SCROLLBAR - bar)
                .w(26)
                .ghost()
                .small()
                .aria_label("更多操作")
                .response();
            ui.dropdown_menu(&more).children(|ui| {
                if ui.menu_item("复制相对路径").clicked() {
                    ui.copy_text(&f.path);
                }
                if ui.menu_item("复制完整路径").clicked() {
                    ui.copy_text(s.repo.root.join(&f.path).display());
                }
                if ui
                    .menu_item("复制差异文本")
                    .disabled(patch.lines.is_empty())
                    .clicked()
                {
                    let mut data = String::new();
                    for l in &patch.lines {
                        if !matches!(l.kind, '@' | '!' | '~') {
                            data.push(l.kind);
                        }
                        data.push_str(&l.text);
                        data.push('\n');
                    }
                    ui.copy_text(data);
                }
            });
            let trigger = ui
                .button("")
                .icon(I::Gear)
                .icon_end(I::ChevronDown)
                .w(42)
                .outline()
                .small()
                .aria_label("差异显示设置")
                .response();
            ui.dropdown_menu(&trigger).children(|ui| {
                if ui.menu_item("显示行号").checked(!hide_numbers).clicked() {
                    hide_numbers = !hide_numbers;
                }
                if ui.menu_item("显示空白字符").checked(show_spaces).clicked() {
                    show_spaces = !show_spaces;
                }
            });
        });
    ui.row().w_fill().h(1).bg(palette.divider).children(|_| {});
    if mode != s.editor.diff_mode
        && let Some(editor) = &mut s.conflict
    {
        editor.jump = !editor.preview.blocks.is_empty();
    }
    s.editor.diff_mode = mode;
    s.editor.hide_numbers = hide_numbers;
    s.editor.hide_spaces = !show_spaces;
    if merging && s.repo.current().rebasing {
        ui.text("变基中 · 当前为变基目标及已重放内容，传入为正在重放的提交")
            .text_size(11)
            .w_fill()
            .muted();
    }
    if f.submodule && f.code != 'D' {
        let open = ui.row().w_fill().h(34).px(8).gap(8).children(|ui| {
            let clicked = ui.button("打开子仓库").small().clicked();
            ui.text("在子仓库查看并提交文件，再回到父仓库暂存并提交指针。")
                .w_fill()
                .truncate()
                .text_size(12)
                .muted();
            clicked
        });
        if open {
            open_submodule(ui, s, s.repo.root.join(&f.path));
            return;
        }
    }
    let operation = match patch.note.is_empty() {
        false => {
            center(ui, &patch.note);
            None
        }
        true => patch_view(
            ui,
            (
                &f.path,
                &s.commit,
                s.selected.as_ref().map(|v| matches!(v.0, Source::Index)),
            ),
            &f,
            patch,
            &s.editor,
            s.selected.as_ref().map(|(source, _)| source),
            s.conflict.as_deref_mut(),
        ),
    };
    if merging {
        conflict::footer(ui, s);
        return;
    }
    match operation {
        Some(Action::Hunk(git::HunkOp::Discard, hunk)) => {
            s.editor.discard = Some(hunk);
            ui.open_dialog("discard-hunk");
        }
        Some(action @ Action::Reverse { .. }) => {
            s.forms.reverse = Some(action);
            ui.open_dialog("reverse");
        }
        Some(action) => s.request(Job::Write(action)),
        None => {}
    }
}

pub(super) fn code_line(
    ui: &mut Ui<'_>,
    numbers: Option<[Option<usize>; 2]>,
    kind: char,
    text: &str,
    show_spaces: bool,
    skip: f32,
) {
    let palette = colors(ui);
    let bg = match kind {
        '+' | '<' => palette.addition,
        '-' => palette.deletion,
        '>' => palette.hover,
        '|' | '~' => palette.panel,
        _ => palette.background,
    };
    let foreground = match kind {
        '<' => palette.shade(0x006845, 0x87e8b0),
        '>' => palette.blue,
        '|' | '~' => palette.muted,
        _ => palette.code,
    };
    ui.row()
        .w_fill()
        .h(LINE_HEIGHT)
        .gap(0)
        .font(CODE_FONT)
        .text_size(CODE_SIZE)
        .line_height(LINE_HEIGHT)
        .text_color(foreground)
        .children(|ui| {
            if let Some(numbers) = numbers {
                for number in numbers {
                    ui.text(number.map(|n| n.to_string()).unwrap_or_default())
                        .w(NUMBER_WIDTH)
                        .text_color(palette.gutter);
                }
                ui.column()
                    .w(1)
                    .h_fill()
                    .bg(palette.divider)
                    .children(|_| {});
            }
            let font = Font::new(CODE_FONT, ui.theme().text_size(CODE_SIZE));
            let cell = ui.font_system().metrics(font).cell;
            let start = 3. * cell + skip;
            ui.stack().fill().bg(bg).children(|ui| {
                if kind == '~' {
                    ui.text(text).ml(cell).truncate();
                    return;
                }
                ui.text(kind).ml(cell);
                ui.text(text).ml(start).truncate().selectable();
                if !show_spaces {
                    return;
                }
                let fonts = ui.font_system().clone();
                ui.canvas(Sizing::FILL, Sizing::FILL)
                    .pointer_events_none()
                    .paint(|p| {
                        let color = bg.mix(palette.code, 0.22);
                        let mut dot = |x| p.rounded(Rect::new(x - 1., 6., 2., 2.), 1., color);
                        dot(cell * 0.5);
                        if kind == ' ' {
                            dot(cell * 1.5);
                        }
                        dot(cell * 2.5);
                        fonts.clusters(font, text, TextDirection::Ltr, |c| {
                            if &text[c.range] == " " {
                                dot(start + c.x + c.width * 0.5);
                            }
                        });
                    });
            });
        });
}

fn visible_text(text: &str, offset: f32, cell: f32, width: f32) -> (&str, f32) {
    if text.len() <= 1024 || !text.is_ascii() {
        return (text, 0.);
    }
    let first = ((offset / cell) as usize)
        .saturating_sub(48)
        .min(text.len());
    let end = (first + (width / cell).ceil() as usize + 80).min(text.len());
    (&text[first..end], first as f32 * cell)
}

pub(super) fn patch_view(
    ui: &mut Ui<'_>,
    key: impl std::hash::Hash,
    f: &File,
    patch: &Patch,
    editor: &composer::Editor,
    source: Option<&Source>,
    mut conflict: Option<&mut conflict::Editor>,
) -> Option<Action> {
    let mut operation = None;
    let bar = ui.local("diff-bar", f32::default);
    let next_bar = ui.key((key, editor.diff_mode), |ui| {
        if editor.diff_mode == DiffMode::Split {
            operation = split::show(ui, f, patch, editor, source, conflict);
            return SCROLLBAR;
        }
        let view_width = ui.available_width().max(260.) - bar;
        let font = Font::new(CODE_FONT, ui.theme().text_size(CODE_SIZE));
        let cell = ui.font_system().metrics(font).cell;
        let gutter = match editor.hide_numbers {
            true => 0.,
            false => GUTTER_WIDTH,
        };
        let min_width = (patch.max_width + 3) as f32 * cell + gutter + SCROLLBAR;
        let offset = ui.local("diff-x", || 0.);
        let (list, scroll) =
            ui.scroll().both_axes().fill().children_with_response(|ui| {
                ui.column().fill().min_w(min_width).children(|ui| {
                    ui.list(patch.lines.len())
                        .estimated_row_height(LINE_HEIGHT)
                        .scrollbar(cpui::Scrollbar::Auto)
                        .fill()
                        .show(|ui, i| {
                            let line = &patch.lines[i];
                            if line.kind == '!' {
                                ui.column()
                                    .offset(offset, 0)
                                    .w(view_width)
                                    .gap(0)
                                    .children(|ui| {
                                        conflict.as_deref_mut().unwrap().header(ui, patch, i);
                                    });
                                return;
                            }
                            if line.kind == '@' {
                                let action =
                                    ui.column().offset(offset, 0).w(view_width).gap(0).children(
                                        |ui| hunk_header(ui, f, patch, i, gutter, source),
                                    );
                                if action.is_some() {
                                    operation = action;
                                }
                                return;
                            }
                            let numbers = (!editor.hide_numbers).then_some([line.old, line.new]);
                            let (body, skip) = visible_text(&line.text, offset, cell, view_width);
                            code_line(ui, numbers, line.kind, body, !editor.hide_spaces, skip);
                        })
                })
            });
        if let Some(row) = conflict.and_then(|e| e.jump_row(patch)) {
            ui.set_top_row(&list, row.saturating_sub(1), 0.);
            ui.set_scroll_offset_x(&scroll, 0.);
        }
        // Keep the action buttons in the viewport when scrolling long code lines.
        let x = ui.scroll_metrics_x(&scroll).unwrap_or_default();
        if x.offset != offset {
            ui.local_mut("diff-x", || 0., |v| *v = x.offset);
            ui.request_repaint();
        }
        // The list's scrollbar sits at the far end of the horizontally scrolled content.
        match ui.scroll_metrics(&list) {
            Some(y) if y.max_offset() > 0. => (SCROLLBAR - (x.max_offset() - x.offset)).max(0.),
            _ => 0.,
        }
    });
    if next_bar != bar {
        ui.local_mut("diff-bar", f32::default, |v| *v = next_bar);
        ui.request_repaint();
    }
    operation
}
pub fn staging(ui: &mut Ui<'_>, s: &mut State, width: &mut f32, height: &mut f32) {
    ui.resizable(width)
        .min(340)
        .min_rest(305)
        .first(|ui| {
            ui.resizable(height)
                .vertical()
                .min(67)
                .min_rest(93)
                .first(|ui| section(ui, s, Source::Index))
                .second(|ui| section(ui, s, Source::Work));
        })
        .second(|ui| preview(ui, s));
}

fn preview(ui: &mut Ui<'_>, s: &mut State) {
    let palette = colors(ui);
    let theme = Theme {
        control_height_sm: 22.,
        font_size_sm: 11.,
        radius: 0.,
        spacing: 4.,
        foreground: palette.code,
        surface: palette.shade(0xe1e1e1, 0x324055),
        border_strong: palette.shade(0xadadad, 0x637892),
        ..ui.theme()
    };
    ui.with_theme(theme, |ui| diff(ui, s));
}

pub fn commit_details(ui: &mut Ui<'_>, s: &mut State, index: usize, ratio: &mut f32) {
    let palette = colors(ui);
    let available = ui.available_width() - SPLITTER;
    let mut width = available * *ratio;
    ui.resizable(&mut width)
        .min(255)
        .min_rest(360)
        .first(|ui| {
            let theme = Theme {
                control_height_sm: 23.,
                font_size_sm: 12.,
                radius: 0.,
                surface: palette.shade(0xe5e5e5, 0x324055),
                border_strong: palette.shade(0xadadad, 0x637892),
                ..ui.theme()
            };
            ui.with_theme(theme, |ui| commit_files(ui, s, index));
        })
        .second(|ui| preview(ui, s));
    *ratio = width / available;
}
