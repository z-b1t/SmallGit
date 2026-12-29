use super::*;

#[derive(Default)]
pub(super) struct Form {
    page: usize,
    name: String,
    target: String,
    specified: bool,
    checkout: bool,
    confirm: bool,
}

impl Forms {
    pub fn open_branch(&mut self, ui: &mut Ui<'_>, oid: Option<&str>, switch: Option<&str>) {
        self.branch_base = oid.map(str::to_owned);
        self.branch = Form {
            page: if switch.is_some() { 2 } else { 0 },
            target: switch.unwrap_or_default().into(),
            specified: oid.is_some(),
            checkout: true,
            ..Default::default()
        };
        ui.open_dialog("branch");
    }
}

pub(super) fn show(ui: &mut Ui<'_>, s: &mut State) {
    let palette = colors(ui);
    panel(ui, "branch", "分支", 610., |ui| {
        let locked = s.locked();
        let form = &mut s.forms.branch;
        let repo = &s.repo;
        let head = repo.current();
        let prev = form.page;
        tabs(
            ui,
            &mut form.page,
            &[
                (I::GitBranch, "新分支"),
                (I::Minus, "删除分支"),
                (I::ArrowRight, "切换分支"),
            ],
        );
        if prev != form.page {
            form.confirm = false;
        }
        let action = ui
            .column()
            .w_fill()
            .bg(palette.background)
            .border(1, palette.edge)
            .p(10)
            .gap(7)
            .children(|ui| {
                branch_line(ui, head, "当前分支    ", "");
                let mut blocked =
                    locked || head.oid.is_empty() || head.rebasing || head.merge.is_some();
                if head.oid.is_empty() {
                    ui.text("请先完成首次提交。").text_color(palette.red);
                } else if head.rebasing || head.merge.is_some() {
                    ui.text("请先完成当前变基或合并。").text_color(palette.red);
                }
                if form.page == 0 {
                    let base = s.forms.branch_base.get_or_insert_default();
                    ui.row().w_fill().gap(10).children(|ui| {
                        label(ui, "新分支", 78);
                        ui.text_input(&mut form.name)
                            .aria_label("新分支名称")
                            .w_fill()
                            .autofocus()
                            .placeholder("例如 feature/inventory");
                    });
                    let name = form.name.trim();
                    let duplicate = repo.refs.iter().any(|r| r.group == 0 && r.name == name);
                    ui.row().w_fill().pl(88).children(|ui| {
                        if duplicate {
                            ui.text("同名本地分支已存在。").text_color(palette.red);
                        } else if name.is_empty() {
                            ui.text("输入名称后可预览分支路径").muted();
                        } else {
                            ui.text(format_args!("refs/heads/{name}"))
                                .w_fill()
                                .truncate()
                                .text_color(palette.blue);
                        }
                    });
                    ui.row().w_fill().gap(10).children(|ui| {
                        label(ui, "起始提交", 78);
                        ui.radio(&mut form.specified, false, "当前提交");
                        ui.text(git::short(&head.oid)).mono().muted();
                    });
                    ui.row().w_fill().pl(88).gap(7).children(|ui| {
                        ui.radio(&mut form.specified, true, "指定提交");
                        if ui
                            .text_input(base)
                            .aria_label("起始提交")
                            .placeholder("提交 ID、分支或标签")
                            .w_fill()
                            .changed()
                        {
                            form.specified = true;
                        }
                        let trigger = ui
                            .button("…")
                            .outline()
                            .aria_label("选择历史提交")
                            .response();
                        ui.dropdown_menu(&trigger).children(|ui| {
                            for c in &repo.log {
                                let subject: String = c.subject.chars().take(36).collect();
                                if ui
                                    .menu_item(format_args!("{}   {subject}", git::short(&c.oid)))
                                    .clicked()
                                {
                                    base.clone_from(&c.oid);
                                    form.specified = true;
                                }
                            }
                        });
                    });
                    ui.row().pl(88).children(|ui| {
                        ui.checkbox(&mut form.checkout, "检出新分支");
                    });
                    let revision = if form.specified {
                        base.trim()
                    } else {
                        &head.oid
                    };
                    blocked |= duplicate || name.is_empty() || revision.is_empty();
                    return ui.row().w_fill().justify_end().gap(7).children(|ui| {
                        actions(ui, "branch", "创建分支", blocked).then(|| Action::CreateBranch {
                            branch: name.into(),
                            revision: revision.into(),
                            checkout: form.checkout,
                        })
                    });
                }
                let delete = form.page == 1;
                let choices: Vec<_> = repo
                    .refs
                    .iter()
                    .filter(|r| r.group == 0 && !r.is_current_branch(head))
                    .map(|r| (r.name.clone(), r.name.as_str()))
                    .collect();
                if choices.is_empty() {
                    ui.text("没有其他本地分支。").muted();
                } else if ui
                    .combobox(&mut form.target, &choices)
                    .placeholder("选择本地分支")
                    .w_fill()
                    .changed()
                {
                    form.confirm = false;
                }
                let target = repo
                    .refs
                    .iter()
                    .find(|r| r.group == 0 && !r.is_current_branch(head) && r.name == form.target);
                if delete {
                    ui.text("仅删除本地分支。Git 会阻止删除尚未合并的分支。")
                        .muted();
                    ui.checkbox(&mut form.confirm, "确认删除所选分支")
                        .disabled(target.is_none());
                    blocked |= !form.confirm;
                } else if !repo.status.clean() {
                    ui.text("切换时会保留可带到目标分支的更改，存在覆盖风险时停止。")
                        .muted();
                }
                ui.row().w_fill().justify_end().gap(7).children(|ui| {
                    if actions(
                        ui,
                        "branch",
                        if delete {
                            "删除分支"
                        } else {
                            "切换分支"
                        },
                        blocked || target.is_none(),
                    ) {
                        target.cloned().map(if delete {
                            Action::DeleteBranch
                        } else {
                            Action::Checkout
                        })
                    } else {
                        None
                    }
                })
            });
        if let Some(action) = action {
            ui.close_dialog("branch");
            s.request(Job::Write(action));
        }
    });
}
