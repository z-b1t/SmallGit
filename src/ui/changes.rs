use super::*;
use cpui::Align;
use std::sync::Arc;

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
            Source::History { .. } => unreachable!(),
        };
        cache.view(files, &self.editor.search, self.editor.by_path)
    }
}

fn status_style(code: char) -> Color {
    match code {
        'A' => TEAL,
        '?' => VIOLET,
        'U' | 'D' => RED,
        'R' | 'C' => BLUE,
        _ => Color::hex(0xb66b00),
    }
}
pub(super) fn badge(ui: &mut Ui<'_>, code: char) {
    let (color, icon) = match code {
        'M' => (Color::hex(0xffa900), I::Edit),
        'D' => (RED, I::Minus),
        'A' => (TEAL, I::Plus),
        '?' => (Color::hex(0x6750c8), I::Help),
        'R' | 'C' => (BLUE, I::ArrowRight),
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
    let mut theme = ui.theme();
    theme.control_height_sm = 16.;
    theme.font_size_sm = 13.;
    theme.radius = 3.;
    theme.foreground = Color::hex(0x666666);
    theme.muted = WHITE;
    ui.row().bg(Color::hex(0xeeeeee)).rounded(3).children(|ui| {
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
    let count = s.list(&source).len();
    let editable = !matches!(source, Source::History { .. });
    let chosen = s
        .selected
        .as_ref()
        .and_then(|(src, i)| (*src == source).then_some(*i));
    let view = editable.then(|| s.file_view(&source));
    let visible = view.as_ref().map_or(&[][..], |v| v.rows.as_slice());
    let rows = if editable { visible.len() } else { count };
    let add = source == Source::Work;
    let title = match source {
        Source::Index => "已暂存文件",
        Source::Work => "未暂存文件",
        Source::History { .. } => "更改的文件",
    };
    ui.row()
        .w_fill()
        .h(if editable { 28 } else { 30 })
        .px(if editable { 5 } else { 11 })
        .gap(7)
        .bg(if editable { composer::BAR } else { PANEL })
        .children(|ui| {
            if editable {
                ui.text(format_args!("{title}  （{rows} 文件）"))
                    .text_size(12)
                    .font_bold()
                    .w_fill()
                    .truncate();
                batch(ui, s, &source, view.as_ref().unwrap(), chosen);
                return;
            }
            ui.text(format_args!("{title}  ({count})")).font_semibold();
        });
    rule(ui);
    if rows == 0 && editable {
        if count == 0 {
            ui.column().fill().bg(WHITE).children(|_| {});
        } else {
            center(ui, "没有匹配的文件");
        }
        return;
    }
    if rows == 0 {
        center(
            ui,
            if s.busy() && s.tab_target().is_none() {
                "正在读取…"
            } else {
                "该提交未更改文件"
            },
        );
        return;
    }
    let mut clicked = None;
    let mut stage = None;
    let mut conflict = None;
    let mut discard = None;
    let mut open_repo = None;
    let mut external = None;
    ui.list(rows)
        .row_height(if editable { 24 } else { 26 })
        .fill()
        .show(|ui, row| {
            let i = if editable { visible[row] } else { row };
            let f = &s.list(&source)[i];
            let selected =
                chosen == Some(i) || editable && chosen.is_some() && s.editor.marked.contains(&i);
            ui.row()
                .fill()
                .pl(10)
                .pr(6)
                .gap(4)
                .bg(if editable && selected {
                    Color::hex(0xeeeeee)
                } else if selected {
                    Color::hex(0xe0edff)
                } else {
                    WHITE
                })
                .when(!selected, |r| r.hover(|t| t.bg(HOVER)))
                .children(|ui| {
                    let (_, r) = ui.key(f, |ui| {
                        ui.row().fill().gap(8).children_with_response(|ui| {
                            if editable {
                                badge(ui, f.code);
                                let name = if s.editor.short_paths {
                                    f.path.rsplit('/').next().unwrap_or(&f.path).to_owned()
                                } else {
                                    f.label()
                                };
                                ui.text(name).w_fill().truncate().text_size(13);
                                return;
                            }
                            let color = status_style(f.code);
                            ui.row()
                                .size(16, 16)
                                .center()
                                .rounded(3)
                                .bg(WHITE.mix(color, 0.13))
                                .children(|ui| {
                                    ui.text(f.code).text_size(11).text_color(color).font_bold();
                                });
                            ui.text(f.label())
                                .w_fill()
                                .truncate()
                                .text_color(if selected { BLUE } else { INK });
                        })
                    });
                    if r.clicked() {
                        clicked = Some(i);
                    }
                    let action = if f.code == 'U' {
                        "标记冲突已解决…"
                    } else if add {
                        "暂存文件"
                    } else {
                        "取消暂存"
                    };
                    ui.context_menu(&r).children(|ui| {
                        if f.submodule && f.code != 'D' && ui.menu_item("打开子仓库").clicked()
                        {
                            open_repo = Some(s.repo.root.join(&f.path));
                        }
                        if ui.menu_item("查看差异").icon(I::FileCode).clicked() {
                            clicked = Some(i);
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
                                .icon(if add { I::Plus } else { I::Minus })
                                .clicked()
                            {
                                stage = Some(i);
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
    if let Some(path) = open_repo {
        open_submodule(ui, s, path);
        return;
    }
    if let Some(tool) = external {
        external::open(ui, s, tool);
    } else if let Some((path, op)) = conflict {
        s.request(Job::InspectConflict(s.repo.status.clone(), path, op));
    } else if let Some(i) = discard {
        s.request(Job::Inspect(s.list(&source)[i].clone()));
    } else if let Some(i) = stage {
        let f = s.list(&source)[i].clone();
        if f.code == 'U' {
            s.request(Job::InspectConflict(
                s.repo.status.clone(),
                f.path,
                git::ConflictOp::Resolve,
            ));
        } else {
            s.selected = Some((source, i));
            s.patch = Patch::note("正在更新暂存区…");
            s.request(Job::Write(Action::Stage { file: Some(f), add }));
        }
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

fn commit_files(ui: &mut Ui<'_>, s: &mut State, i: usize) {
    let c = &s.repo.log[i];
    ui.row()
        .w_fill()
        .h(30)
        .px(10)
        .gap(7)
        .bg(PANEL)
        .children(|ui| {
            if ui
                .button(git::short(&c.oid))
                .icon(I::Copy)
                .small()
                .ghost()
                .clicked()
            {
                ui.copy_text(&c.oid);
                ui.toast("已复制提交 ID");
            }
            ui.text(&c.author).w_fill().truncate();
            ui.text(&c.date).text_size(12).muted();
        });
    rule(ui);
    ui.column().w_fill().px(12).py(9).gap(4).children(|ui| {
        ui.text(&c.subject)
            .w_fill()
            .truncate()
            .font_semibold()
            .selectable();
        if c.parents.len() > 1 {
            ui.text(format_args!(
                "对比第一父提交  {}",
                git::short(&c.parents[0])
            ))
            .text_size(12)
            .muted();
        }
    });
    if let Some(src) = s.history_source() {
        section(ui, s, src);
    }
}
// Both the file-status page and the history workspace use this header.
fn hunk_actions(ui: &mut Ui<'_>, hunk: &git::Hunk, staged: bool) -> Option<git::HunkOp> {
    use git::HunkOp;
    ui.text(hunk.label())
        .text_color(MUTED)
        .text_size(11)
        .w_fill()
        .truncate();
    let mut theme = ui.theme();
    theme.control_height_sm = 20.;
    ui.with_theme(theme, |ui| {
        if staged {
            return ui
                .button("取消暂存区块")
                .outline()
                .small()
                .clicked()
                .then_some(HunkOp::Unstage);
        }
        let stage = ui.button("暂存区块").outline().small().clicked();
        if hunk.file.can_discard() && ui.button("丢弃区块").outline().small().clicked() {
            return Some(HunkOp::Discard);
        }
        stage.then_some(HunkOp::Stage)
    })
}

fn diff(ui: &mut Ui<'_>, s: &mut State) {
    let editable = s.commit.is_none();
    let mut hide_numbers = s.editor.hide_numbers;
    let Some(f) = s.selected_file() else {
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
    let patch = &s.patch;
    if s.settings.ignore_space {
        ui.row().w_fill().h(22).px(8).bg(HOVER).children(|ui| {
            ui.text(if editable {
                "已忽略空白变化，整文件操作仍包含全部改动。关闭此设置后可操作区块。"
            } else {
                "已忽略空白变化"
            })
            .text_size(12)
            .text_color(BLUE)
            .w_fill()
            .truncate();
        });
    }
    ui.row()
        .w_fill()
        .h(if editable { 28 } else { 30 })
        .px(if editable { 6 } else { 11 })
        .gap(8)
        .bg(if editable { composer::BAR } else { PANEL })
        .children(|ui| {
            if editable {
                badge(ui, f.code);
                ui.text(&f.path)
                    .w_fill()
                    .truncate()
                    .font_bold()
                    .text_size(12)
                    .selectable();
                let trigger = ui
                    .button("")
                    .icon(I::Settings)
                    .icon_end(I::ChevronDown)
                    .outline()
                    .small()
                    .aria_label("差异显示设置")
                    .response();
                ui.dropdown_menu(&trigger).children(|ui| {
                    if ui.menu_item("显示行号").checked(!hide_numbers).clicked() {
                        hide_numbers = !hide_numbers;
                    }
                });
                let more = ui
                    .button("")
                    .icon(I::More)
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
                            if l.kind != '@' {
                                data.push(l.kind);
                            }
                            data.push_str(&l.text);
                            data.push('\n');
                        }
                        ui.copy_text(data);
                    }
                });
                return;
            }
            ui.icon(I::FileCode).size(16).text_color(BLUE);
            ui.text(&f.path)
                .w_fill()
                .truncate()
                .font_medium()
                .selectable();
            ui.text("只读").text_size(12).muted();
            if !patch.lines.is_empty() {
                ui.text(format_args!("+{}", patch.adds))
                    .text_color(TEAL)
                    .mono()
                    .font_semibold();
                ui.text(format_args!("−{}", patch.dels))
                    .text_color(RED)
                    .mono()
                    .font_semibold();
            }
        });
    rule(ui);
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
    if !patch.note.is_empty() {
        center(ui, &patch.note);
        s.editor.hide_numbers = hide_numbers;
        return;
    }
    let key = (
        &f.path,
        &s.commit,
        s.selected.as_ref().map(|v| matches!(v.0, Source::Index)),
    );
    let in_index = matches!(s.selected, Some((Source::Index, _)));
    let operation = patch_view(
        ui,
        key,
        f,
        patch,
        hide_numbers,
        editable.then_some(in_index),
    );
    s.editor.hide_numbers = hide_numbers;
    if let Some((op, hunk)) = operation {
        if op == git::HunkOp::Discard {
            s.editor.discard = Some(hunk);
            ui.open_dialog("discard-hunk");
        } else {
            s.request(Job::Write(Action::Hunk(op, hunk)));
        }
    }
}

pub(super) fn patch_view(
    ui: &mut Ui<'_>,
    key: impl std::hash::Hash,
    f: &File,
    patch: &Patch,
    hide_numbers: bool,
    staged: Option<bool>,
) -> Option<(git::HunkOp, git::Hunk)> {
    let mut operation = None;
    let editable = staged.is_some();
    ui.key(key, |ui| {
        let view_width = (ui.available_width() - 9.).max(260.);
        let font = cpui::Font::mono(if editable { 12. } else { 13. });
        let cell = ui.font_system().measure(font, "0000000000").max(10.) / 10.;
        let min_width = patch.max_width as f32 * cell + if editable { 110. } else { 150. };
        let offset = ui.local("diff-x", || 0.);
        let (_, scroll) = ui.scroll().both_axes().fill().children_with_response(|ui| {
            ui.column().fill().min_w(min_width).children(|ui| {
                ui.list(patch.lines.len())
                    .row_height(if editable { 20 } else { 21 })
                    .fill()
                    .show(|ui, i| {
                        let line = &patch.lines[i];
                        if line.kind == '@' {
                            if let Some(in_index) = staged {
                                let Ok(index) = patch.headers.binary_search(&i) else {
                                    return;
                                };
                                let n = index + 1;
                                ui.row()
                                    .offset(offset, 0)
                                    .w(view_width)
                                    .h_fill()
                                    .px(6)
                                    .gap(5)
                                    .bg(Color::hex(0xf9f9f9))
                                    .children(|ui| {
                                        if !hide_numbers && view_width > 380. {
                                            ui.column().w(65).children(|_| {});
                                        }
                                        if let Some(hunk) = patch.hunk(f, n) {
                                            if let Some(op) = hunk_actions(ui, &hunk, in_index) {
                                                operation = Some((op, hunk));
                                            }
                                        } else {
                                            ui.text(format_args!("块 {n}   {}", line.text))
                                                .text_size(11)
                                                .text_color(MUTED)
                                                .w_fill()
                                                .truncate();
                                            ui.text("请按文件操作").text_size(11).text_color(MUTED);
                                        }
                                    });
                                return;
                            }
                            ui.row()
                                .fill()
                                .px(12)
                                .bg(Color::hex(0xeff6ff))
                                .children(|ui| {
                                    ui.text(&line.text).text_color(BLUE).mono().text_size(12);
                                });
                            return;
                        }
                        let (bg, fg, gutter) = match line.kind {
                            '+' => (
                                Color::hex(0xe2f8e9),
                                Color::hex(0x116338),
                                Color::hex(0xcaf0d7),
                            ),
                            '-' => (
                                Color::hex(0xffe8e8),
                                Color::hex(0x9b2430),
                                Color::hex(0xffd7d9),
                            ),
                            _ => (WHITE, INK, Color::hex(0xf7f9fb)),
                        };
                        let bg = if editable {
                            match line.kind {
                                '+' => Color::hex(0xdcffdc),
                                '-' => Color::hex(0xffe8e8),
                                _ => WHITE,
                            }
                        } else {
                            bg
                        };
                        let fg = if editable { INK } else { fg };
                        ui.row()
                            .fill()
                            .gap(if editable { 4 } else { 9 })
                            .bg(bg)
                            .mono()
                            .text_size(if editable { 12 } else { 13 })
                            .children(|ui| {
                                if !hide_numbers {
                                    ui.row()
                                        .w(if editable { 72 } else { 104 })
                                        .h_fill()
                                        .pr(5)
                                        .bg(if editable { WHITE } else { gutter })
                                        .text_color(MUTED)
                                        .text_size(if editable { 11 } else { 12 })
                                        .children(|ui| {
                                            for n in [line.old, line.new] {
                                                ui.text(
                                                    n.map(|v| v.to_string()).unwrap_or_default(),
                                                )
                                                .w(if editable { 33 } else { 48 })
                                                .text_align(Align::End);
                                            }
                                        });
                                }
                                ui.text(line.kind).w(10).text_color(fg);
                                // Slice only single-byte monospaced rows. Keep Unicode
                                // shaping and the full copy/apply data untouched.
                                let body = &line.text;
                                if body.len() > 1024 && body.is_ascii() {
                                    let first = ((offset / cell) as usize)
                                        .saturating_sub(48)
                                        .min(body.len());
                                    let end = (first + (view_width / cell).ceil() as usize + 80)
                                        .min(body.len());
                                    ui.text(&body[first..end])
                                        .ml(first as f32 * cell)
                                        .text_color(fg)
                                        .selectable();
                                } else {
                                    ui.text(body).text_color(fg).selectable();
                                }
                            });
                    });
            });
        });
        // Keep the action buttons in the viewport when scrolling long code lines.
        let x = ui.scroll_offset_x(&scroll);
        if x != offset {
            ui.local_mut("diff-x", || 0., |v| *v = x);
            ui.request_repaint();
        }
    });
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
        .second(|ui| diff(ui, s));
}

pub fn commit_details(ui: &mut Ui<'_>, s: &mut State, index: usize, width: &mut f32) {
    ui.resizable(width)
        .min(255)
        .min_rest(360)
        .first(|ui| commit_files(ui, s, index))
        .second(|ui| diff(ui, s));
}
