use super::*;
use std::collections::BTreeSet;

#[derive(Default)]
pub struct Form {
    status: Arc<git::Status>,
    page: usize,
    query: String,
    short: bool,
    by_path: bool,
    index: changes::FileIndex,
    pub selected: BTreeSet<usize>,
    preview: Option<usize>,
    pub patch: Patch,
    pub plan: Option<Box<git::DiscardBatch>>,
}

pub fn open_discard(ui: &mut Ui<'_>, s: &mut State) {
    let mut form = Form {
        status: s.repo.status.clone(),
        ..Form::default()
    };
    if let Some((Source::Work, i)) = s.selected {
        form.preview = Some(i);
        let work = &s.repo.status.work;
        for n in s.editor.marked.iter().copied().chain([i]) {
            if work.get(n).is_some_and(File::can_discard) {
                form.selected.insert(n);
            }
        }
        form.patch = Patch::note("读取差异…");
        s.request(Job::DiscardDiff(work[i].clone()));
    }
    s.forms.batch = Some(form);
    ui.open_dialog("discard-files");
}

impl Form {
    fn files(
        &mut self,
        ui: &mut Ui<'_>,
        files: &[File],
        height: f32,
        editor: &mut composer::Editor,
    ) -> Option<Job> {
        let palette = colors(ui);
        let view = self.index.view(files, &self.query, self.by_path);
        let can_select = |i: usize| files[i].can_discard() || files[i].code == '?';
        ui.row()
            .w_fill()
            .h(34)
            .px(8)
            .gap(9)
            .bg(palette.panel)
            .children(|ui| {
                let mut all = !view.rows.is_empty()
                    && view
                        .rows
                        .iter()
                        .all(|&i| !can_select(i) || self.selected.contains(&i));
                if ui
                    .checkbox(&mut all, "全选")
                    .tooltip("仅选择当前筛选的文件")
                    .changed()
                {
                    for &i in &view.rows {
                        if all && can_select(i) {
                            self.selected.insert(i);
                        } else {
                            self.selected.remove(&i);
                        }
                    }
                }
                ui.select(
                    &mut self.by_path,
                    &[(false, "按文件状态排序"), (true, "按路径排序")],
                )
                .w(144);
                ui.checkbox(&mut self.short, "仅文件名");
                ui.text(format_args!(
                    "已选 {} / {} 个文件",
                    self.selected.len(),
                    files.len()
                ))
                .font_semibold();
                ui.spacer();
                if ui
                    .text_input(&mut self.query)
                    .w(230)
                    .aria_label("筛选丢弃文件")
                    .placeholder("搜索文件")
                    .changed()
                {
                    let filtered = self.index.view(files, &self.query, self.by_path);
                    self.selected.retain(|&i| filtered.included[i]);
                    self.preview = self.preview.filter(|&i| filtered.included[i]);
                }
            });
        rule(ui);
        let mut job = None;
        ui.row().w_fill().h(height).gap(0).children(|ui| {
            ui.column().fill().children(|ui| {
                if view.rows.is_empty() {
                    center(
                        ui,
                        if files.is_empty() {
                            "没有未暂存的改动"
                        } else {
                            "没有匹配的文件"
                        },
                    );
                    return;
                }
                ui.list(view.rows.len())
                    .row_height(25)
                    .fill()
                    .show(|ui, row| {
                        let i = view.rows[row];
                        let f = &files[i];
                        ui.row()
                            .fill()
                            .px(8)
                            .gap(6)
                            .bg(if self.preview == Some(i) {
                                palette.hover
                            } else {
                                palette.background
                            })
                            .children(|ui| {
                                let mut selected = self.selected.contains(&i);
                                if ui
                                    .checkbox(&mut selected, "")
                                    .aria_label(format_args!("丢弃 {}", f.path))
                                    .disabled(!can_select(i))
                                    .changed()
                                {
                                    if selected {
                                        self.selected.insert(i);
                                    } else {
                                        self.selected.remove(&i);
                                    }
                                }
                                let (_, r) = ui
                                    .row()
                                    .fill()
                                    .gap(7)
                                    .hover(|r| r.bg(palette.hover))
                                    .children_with_response(|ui| {
                                        changes::badge(ui, f.code);
                                        let name = if self.short {
                                            f.path.rsplit('/').next().unwrap_or(&f.path)
                                        } else {
                                            &f.path
                                        };
                                        ui.text(name).w_fill().truncate();
                                        if f.code == '?' {
                                            ui.text("未跟踪")
                                                .text_color(palette.violet)
                                                .text_size(12);
                                        }
                                    });
                                if r.clicked() {
                                    self.preview = Some(i);
                                    self.patch = Patch::note("读取差异…");
                                    job = Some(Job::DiscardDiff(f.clone()));
                                }
                            });
                    });
            });
            ui.column().w(1).h_fill().bg(palette.line).children(|_| {});
            ui.column().fill().gap(0).children(|ui| {
                if let Some(f) = self.preview.and_then(|i| files.get(i)) {
                    ui.row()
                        .w_fill()
                        .h(25)
                        .px(8)
                        .bg(palette.panel)
                        .children(|ui| {
                            ui.text(&f.path).w_fill().truncate().font_medium();
                            ui.text(format_args!("+{}", self.patch.adds))
                                .text_color(palette.teal);
                            ui.text(format_args!("−{}", self.patch.dels))
                                .text_color(palette.red);
                            editor.diff_mode.toggle(ui);
                        });
                    if self.patch.note.is_empty() {
                        changes::patch_view(ui, &f.path, f, &self.patch, editor, None, None);
                    } else {
                        center(ui, &self.patch.note);
                    }
                } else {
                    center(ui, "选择文件以查看差异");
                }
            });
        });
        job
    }

    fn confirm(&mut self, ui: &mut Ui<'_>, locked: bool) -> Option<Job> {
        let palette = colors(ui);
        let plan = self.plan.as_ref()?;
        let confirm = ui
            .dialog("confirm-discard")
            .title("确认丢弃更改")
            .children(|ui| {
                let untracked = plan.files().iter().filter(|f| f.code == '?').count();
                if plan.reset() {
                    ui.text("将用 HEAD 恢复所有已跟踪的更改，暂存区和工作区的修改将永久丢失。")
                        .text_color(palette.red)
                        .w_fill();
                } else {
                    ui.text("选中文件的未暂存修改将永久丢失，已暂存的内容保留。")
                        .text_color(palette.red)
                        .w_fill();
                }
                if plan.has_submodules() {
                    ui.text("子模块将检出对应提交，内部已跟踪的修改（含已暂存）将永久丢失，未跟踪文件保留。")
                        .text_color(palette.red).w_fill();
                }
                if untracked > 0 {
                    ui.text(format_args!(
                        "将永久删除 {untracked} 个未跟踪文件，Git 无法恢复这些文件。"
                    ))
                    .text_color(palette.red)
                    .font_bold()
                    .w_fill();
                }
                let count = plan.files().len() + plan.staged().len();
                ui.text(format_args!("共 {count} 项更改")).font_semibold();
                ui.list(count)
                    .fill()
                    .h((count.min(7) * 25) as u32)
                    .row_height(25)
                    .show(|ui, i| {
                        let (label, f) = if i < plan.files().len() {
                            let f = &plan.files()[i];
                            (if f.code == '?' { "删除" } else { "未暂存" }, f)
                        } else {
                            ("已暂存", &plan.staged()[i - plan.files().len()])
                        };
                        ui.row().fill().gap(7).children(|ui| {
                            ui.text(label).w(50).text_color(if f.code == '?' {
                                palette.red
                            } else {
                                palette.muted
                            });
                            ui.text(f.label()).w_fill().truncate();
                        });
                    });
                buttons(
                    ui,
                    "confirm-discard",
                    if plan.reset() {
                        "确认重置所有"
                    } else {
                        "确认丢弃"
                    },
                    locked,
                )
            });
        if confirm == Some(true) {
            ui.close_dialog("discard-files");
            return self
                .plan
                .take()
                .map(|plan| Job::Write(Action::DiscardBatch(plan)));
        }
        None
    }
}

pub(super) fn show(ui: &mut Ui<'_>, s: &mut State) {
    let palette = colors(ui);
    if !ui.is_dialog_open("discard-files") {
        s.forms.batch = None;
        return;
    }
    let locked = s.locked();
    let Some(form) = &mut s.forms.batch else {
        return;
    };
    let status = form.status.clone();
    let (width, height) = ui.window_size();
    let mut job = None;
    panel(ui, "discard-files", "丢弃更改", width - 28., |ui| {
        tabs(
            ui,
            &mut form.page,
            &[(I::Minus, "恢复文件改动"), (I::Undo, "重置所有")],
        );
        let reset = form.page == 1;
        let blocked = status.head.merge.is_some() || status.head.rebasing || status.conflicts > 0;
        let tracked = status.work.len().saturating_sub(status.untracked);
        let empty = if reset {
            status.head.oid.is_empty() || (tracked == 0 && status.staged.is_empty())
        } else {
            form.selected.is_empty()
        };
        ui.column().w_fill().bg(palette.background).border(1, palette.edge).gap(0).children(|ui| {
            if reset {
                ui.column().w_fill().p(19).gap(10).children(|ui| {
                    branch_line(ui, &status.head, "恢复到当前提交    ", format_args!("   {}", git::short(&status.head.oid)));
                    ui.text(format_args!("将重置 {} 项已暂存和 {tracked} 项未暂存的已跟踪更改。", status.staged.len()));
                    ui.text("将丢失上述所有修改，包括已暂存的新文件。未跟踪文件和忽略的文件会保留。").w_fill().text_color(palette.red);
                });
            } else {
                job = form.files(ui, &status.work, (height - 320.).clamp(160., 286.), &mut s.editor);
            }
            rule(ui);
            ui.row().w_fill().h(41).px(9).gap(7).children(|ui| {
                if blocked {
                    ui.text("请先解决冲突并完成合并或变基。").text_color(palette.red);
                } else if !reset {
                    ui.text("恢复到暂存区版本。勾选的未跟踪文件将被删除。").text_color(palette.muted).text_size(12);
                }
                ui.spacer();
                if actions(ui, "discard-files", if reset { "重置所有" } else { "丢弃更改" }, locked || empty || blocked) {
                    let files = form.selected.iter().map(|&i| status.work[i].clone()).collect();
                    job = Some(Job::InspectBatch(status.clone(), files, reset));
                }
            });
        });
    });
    if let Some(job) = form.confirm(ui, locked).or(job) {
        s.request(job);
    }
}
