use super::*;

fn buttons(ui: &mut Ui<'_>, key: &str, title: &str, disabled: bool) -> bool {
    ui.row().w_fill().pt(8).gap(8).justify_end().children(|ui| {
        let cancel = ui.button("取消").outline().clicked();
        let go = ui.button(title).primary().disabled(disabled).clicked();
        if cancel || go {
            ui.close_dialog(key);
        }
        go
    })
}
pub fn show(ui: &mut Ui<'_>, s: &mut State) {
    ui.dialog("error").title("操作未完成").children(|ui| {
        ui.text(&s.error).text_color(RED).selectable().w_fill();
        ui.row().w_fill().justify_end().children(|ui| {
            if ui.button("关闭").outline().clicked() {
                ui.close_dialog("error");
            }
        });
    });
    ui.dialog("about").title("GitTools").children(|ui| {
        ui.text("本地 Git 客户端  ·  0.1.0").font_semibold();
        ui.text(
            "使用系统 Git 读取和写入仓库。选择侧栏的分支仅查看历史，切换分支请用工具栏的“分支”。",
        )
        .w_fill();
        ui.text("Ctrl+O 打开仓库    F5 刷新").muted();
        ui.text("Ctrl+1 文件状态     Ctrl+2 提交历史").muted();
        if ui.button("知道了").primary().clicked() {
            ui.close_dialog("about");
        }
    });
    ui.dialog("commit")
        .title("提交已暂存的更改")
        .children(|ui| {
            let status = &s.repo.status;
            ui.text(format_args!(
                "{}   ·   {} 个已暂存文件",
                status.head.label(),
                status.staged.len()
            ))
            .font_semibold()
            .w_fill();
            if status.staged.is_empty() {
                ui.text("暂存区为空。请先点击文件旁的加号，选好本次要提交的更改。")
                    .w_fill()
                    .muted();
            } else {
                ui.list(status.staged.len())
                    .h((status.staged.len().min(6) * 23) as f32)
                    .row_height(23)
                    .show(|ui, i| {
                        let f = &status.staged[i];
                        ui.text(format_args!("{}   {}", f.code, f.label()))
                            .w_fill()
                            .truncate();
                    });
            }
            if status.conflicts != 0 {
                ui.text("请先解决冲突。").text_color(RED);
            }
            ui.textarea(&mut s.draft)
                .w_fill()
                .h(108)
                .placeholder("提交说明")
                .autofocus();
            if buttons(
                ui,
                "commit",
                "提交到本地",
                s.draft.trim().is_empty()
                    || status.staged.is_empty()
                    || status.conflicts > 0
                    || s.locked(),
            ) {
                s.request(Job::Write(Action::Commit {
                    message: s.draft.clone(),
                    index: status.index.clone(),
                }));
            }
        });
    ui.dialog("branch").title("本地分支").children(|ui| {
        ui.text(format_args!("当前位置  ·  {}", s.repo.current().label()))
            .w_fill();
        if ui.checkbox(&mut s.create, "创建新分支并切换").changed() {
            s.branch.clear();
        }
        if s.create {
            ui.text_input(&mut s.branch)
                .placeholder("例如 feature/inventory")
                .w_fill();
        } else {
            let choices: Vec<_> = s
                .repo
                .refs
                .iter()
                .filter(|r| r.group == 0 && r.name != s.repo.current().branch)
                .map(|r| (r.name.clone(), r.name.as_str()))
                .collect();
            if choices.is_empty() {
                ui.text("暂无其他本地分支。").muted();
            } else {
                ui.combobox(&mut s.branch, &choices)
                    .placeholder("选择要切换到的分支")
                    .w_fill();
            }
        }
        if !s.repo.status.work.is_empty() || !s.repo.status.staged.is_empty() {
            ui.text("存在本地更改。Git 会保留能带到目标分支的更改，发生覆盖风险时停止。")
                .w_fill()
                .text_color(MUTED);
        }
        if s.repo.current().oid.is_empty() {
            ui.text("请先完成首次提交。").muted();
        }
        if buttons(
            ui,
            "branch",
            if s.create {
                "创建并切换"
            } else {
                "切换分支"
            },
            s.locked() || s.branch.trim().is_empty() || s.repo.current().oid.is_empty(),
        ) {
            s.request(Job::Write(Action::Switch {
                branch: s.branch.trim().to_owned(),
                create: s.create,
            }));
        }
    });
    ui.dialog("network")
        .title(format_args!("{}远程更改", s.network.label()))
        .children(|ui| {
            if s.repo.remotes.is_empty() {
                ui.text("当前仓库尚未设置远程地址。请先在 Git 中添加远程仓库。")
                    .w_fill();
                if ui.button("关闭").outline().clicked() {
                    ui.close_dialog("network");
                }
                return;
            }
            let choices: Vec<_> = s
                .repo
                .remotes
                .iter()
                .map(|r| (r.clone(), r.as_str()))
                .collect();
            ui.text("远程仓库").muted();
            ui.select(&mut s.remote, &choices).w_fill();
            let mut blocked = s.locked();
            if s.network != Network::Fetch {
                ui.text("远程分支").muted();
                ui.text_input(&mut s.destination)
                    .w_fill()
                    .placeholder("远程分支名");
                let src = s.repo.current().label();
                let dst = format!("{}/{}", s.remote, s.destination);
                if s.network == Network::Push {
                    ui.text(format_args!("{src}   →   {dst}"))
                        .font_semibold()
                        .w_fill();
                    ui.text(if s.repo.status.upstream.is_empty() {
                        "首次推送会设置上游分支，不使用强制推送。"
                    } else {
                        "普通推送，远程分支已分叉时停止。"
                    })
                    .w_fill()
                    .muted();
                } else {
                    ui.text(format_args!("{dst}   →   {src}"))
                        .font_semibold()
                        .w_fill();
                    if !s.repo.status.work.is_empty() || !s.repo.status.staged.is_empty() {
                        ui.text("请先处理本地更改，再执行仅快进拉取。")
                            .text_color(RED)
                            .w_fill();
                        blocked = true;
                    } else {
                        ui.text("仅允许快进拉取，分支已分叉时停止。")
                            .w_fill()
                            .muted();
                    }
                }
                if s.repo.current().branch.is_empty() || s.repo.current().oid.is_empty() {
                    ui.text("需要一个有提交的本地分支。").text_color(RED);
                    blocked = true;
                }
                blocked |= s.destination.trim().is_empty();
            } else {
                ui.text("更新远程跟踪引用，保留当前工作区。")
                    .w_fill()
                    .muted();
            }
            if buttons(ui, "network", s.network.label(), blocked) {
                s.request(Job::Write(Action::Remote {
                    kind: s.network,
                    remote: s.remote.clone(),
                    branch: s.destination.trim().into(),
                }));
            }
        });
    ui.dialog("conflict")
        .title("标记冲突已解决")
        .children(|ui| {
            if let Some(file) = s.selected_file().cloned() {
                ui.text(file.label()).w_fill().font_medium();
                ui.text("请确认已在外部编辑器中解决冲突。继续将暂存此文件当前的内容。")
                    .w_fill();
                if buttons(
                    ui,
                    "conflict",
                    "已解决并暂存",
                    file.code != 'U' || s.locked(),
                ) {
                    s.request(Job::Write(Action::Stage {
                        file: Some(file),
                        add: true,
                    }));
                }
            }
        });
}
