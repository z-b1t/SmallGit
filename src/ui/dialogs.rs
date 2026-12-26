use super::*;

#[derive(Default)]
pub struct Forms {
    pub branch_base: Option<String>,
    pub merge: String,
    pub merge_mode: git::MergeMode,
    pub stash_oid: String,
    pub discard: Option<git::DiscardPlan>,
    pub stash_message: String,
    untracked: bool,
    restore_index: bool,
    url: String,
    parent: String,
    directory: String,
}

pub fn buttons(ui: &mut Ui<'_>, key: &str, title: &str, disabled: bool) -> bool {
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
    ui.dialog("open-path")
        .title("打开本地 Git 仓库")
        .children(|ui| {
            ui.text("系统文件夹选择器不可用，请输入或粘贴仓库路径。")
                .w_fill();
            ui.text_input(&mut s.input)
                .w_fill()
                .placeholder("仓库路径")
                .autofocus();
            let path = s.input.trim().trim_matches('"');
            if buttons(ui, "open-path", "打开仓库", path.is_empty() || s.locked()) {
                s.open_path(PathBuf::from(path));
            }
        });
    clone_repo(ui, s);
    operations(ui, s);
    ui.dialog("error").title("操作未完成").children(|ui| {
        ui.text(&s.error).text_color(RED).selectable().w_fill();
        ui.row().w_fill().justify_end().children(|ui| {
            if ui.button("关闭").outline().clicked() {
                ui.close_dialog("error");
            }
        });
    });
    ui.dialog("about").title("GitTools").children(|ui| {
        ui.text(concat!("本地 Git 客户端  ·  ", env!("CARGO_PKG_VERSION")))
            .font_semibold();
        ui.text("使用系统 Git 读取和写入仓库。右键点击分支、提交或文件可查看相关操作。")
            .w_fill();
        ui.text(format_args!(
            "{} 打开仓库    {} 关闭仓库    {REFRESH_KEY} 刷新",
            Shortcut::command('o'),
            Shortcut::command('w')
        ))
        .muted();
        ui.text(format_args!(
            "{} 文件状态     {} 提交历史",
            Shortcut::command('1'),
            Shortcut::command('2')
        ))
        .muted();
        if ui.button("知道了").primary().clicked() {
            ui.close_dialog("about");
        }
    });
    composer::dialogs(ui, s);
    ui.dialog("branch").title("本地分支").children(|ui| {
        branch_line(ui, s.repo.current(), "当前位置  ·  ", "");
        if let Some(oid) = &s.forms.branch_base {
            ui.text(format_args!("从提交 {} 创建新分支并切换", git::short(oid)))
                .text_color(BLUE);
        } else if ui.checkbox(&mut s.create, "创建新分支并切换").changed() {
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
            let branch = s.branch.trim().to_owned();
            let action = if let Some(oid) = s.forms.branch_base.clone() {
                Action::BranchAt { branch, oid }
            } else {
                Action::Switch {
                    branch,
                    create: s.create,
                }
            };
            s.request(Job::Write(action));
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
                let dst = format!("{}/{}", s.remote, s.destination);
                if s.network == Network::Push {
                    branch_line(ui, s.repo.current(), "", format_args!("   →   {dst}"));
                    ui.text(if s.repo.status.upstream.is_empty() {
                        "首次推送会设置上游分支，不使用强制推送。"
                    } else {
                        "普通推送，远程分支已分叉时停止。"
                    })
                    .w_fill()
                    .muted();
                } else {
                    branch_line(ui, s.repo.current(), format_args!("{dst}   →   "), "");
                    if !s.repo.status.clean() {
                        ui.text("请先处理本地更改或完成合并，再执行拉取。")
                            .text_color(RED)
                            .w_fill();
                        blocked = true;
                    } else {
                        ui.text(match s.settings.pull {
                            git::PullMode::FastForwardOnly => "仅允许快进拉取，分支已分叉时停止。",
                            git::PullMode::Merge => "合并拉取。分叉时创建合并提交，可能产生冲突。",
                            git::PullMode::Rebase => "变基拉取。将重新应用本地提交，可能改变提交 ID。冲突后请在终端继续或中止变基。",
                        })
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

fn directory_name(url: &str) -> &str {
    url.trim()
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\', ':'])
        .next()
        .unwrap_or_default()
        .trim_end_matches(".git")
}
fn clone_repo(ui: &mut Ui<'_>, s: &mut State) {
    if let Some(path) = ui
        .file_dialog_result("clone-parent")
        .and_then(|p| p.first())
    {
        s.forms.parent = path.display().to_string();
    }
    ui.dialog("clone").title("克隆仓库").children(|ui| {
        let form = &mut s.forms;
        ui.text("仓库地址").font_medium();
        let auto = form.directory.is_empty() || form.directory == directory_name(&form.url);
        if ui
            .text_input(&mut form.url)
            .w_fill()
            .autofocus()
            .placeholder("https://host/team/project.git")
            .changed()
            && auto
        {
            form.directory = directory_name(&form.url).to_owned();
        }
        ui.text("支持 HTTPS、SSH 和本地绝对路径。请使用系统凭据，勿在地址中填入令牌。")
            .muted()
            .w_fill();
        ui.text("保存到").font_medium();
        ui.row().w_fill().gap(8).children(|ui| {
            ui.text_input(&mut form.parent)
                .w_fill()
                .placeholder("选择父目录");
            if ui.button("浏览…").outline().clicked() {
                ui.show_file_dialog(
                    "clone-parent",
                    cpui::FileDialog::open_folder().title("选择保存仓库的父目录"),
                );
            }
        });
        ui.text("仓库文件夹名称").font_medium();
        ui.text_input(&mut form.directory)
            .w_fill()
            .placeholder("project");
        let name = form.directory.trim();
        let parent = PathBuf::from(form.parent.trim().trim_matches('"'));
        let blocked = !parent.is_absolute()
            || form.url.trim().is_empty()
            || matches!(name, "" | "." | "..")
            || name.contains(['/', '\\', ':'])
            || name.ends_with('.');
        let dest = parent.join(name);
        if !blocked {
            ui.text(dest.display()).text_color(BLUE).w_fill().truncate();
        }
        if buttons(ui, "clone", "克隆并打开", blocked) {
            let url = std::mem::take(&mut form.url);
            form.directory.clear();
            s.request(Job::Clone(url, dest));
        }
    });
}

fn operations(ui: &mut Ui<'_>, s: &mut State) {
    ui.dialog("merge").title("合并分支").children(|ui| {
        let status = &s.repo.status;
        branch_line(ui, &status.head, "合并到当前分支   ", "");
        let items: Vec<_> = s
            .repo
            .refs
            .iter()
            .filter(|r| r.group == 2 || (r.group == 0 && r.name != status.head.branch))
            .map(|r| {
                (
                    r.key.clone(),
                    format!(
                        "{} · {}",
                        if r.group == 2 { "远程" } else { "本地" },
                        r.name
                    ),
                )
            })
            .collect();
        let choices: Vec<_> = items.iter().map(|(k, n)| (k.clone(), n.as_str())).collect();
        if choices.is_empty() {
            ui.text("没有其他本地或远程跟踪分支。").muted();
        } else {
            ui.combobox(&mut s.forms.merge, &choices)
                .placeholder("选择来源分支")
                .w_fill();
        }
        let source = s
            .repo
            .refs
            .iter()
            .find(|r| r.key == s.forms.merge && matches!(r.group, 0 | 2));
        if let Some(r) = source {
            branch_line(
                ui,
                &status.head,
                format_args!("{}  ·  {}   →   ", r.name, git::short(&r.oid)),
                "",
            )
            .text_color(BLUE);
        }
        ui.select(&mut s.forms.merge_mode, &preferences::MERGE)
            .w_fill();
        let blocker = status.merge_blocker();
        if let Some(reason) = blocker {
            ui.text(reason).w_fill().text_color(RED);
        } else {
            ui.text(match s.forms.merge_mode {
                git::MergeMode::FastForwardOnly => "如需创建合并提交，操作将停止。",
                git::MergeMode::PreferFastForward => {
                    "优先快进。分支已分叉时，Git 将尝试创建合并提交。"
                }
                git::MergeMode::NoFastForward => "即使可以快进，也为合并创建一个提交。",
            })
            .muted()
            .w_fill();
        }
        if buttons(
            ui,
            "merge",
            "合并",
            blocker.is_some() || source.is_none() || s.locked(),
        ) && let Some(r) = source
        {
            s.request(Job::Write(Action::Merge {
                source: r.clone(),
                mode: s.forms.merge_mode,
            }));
        }
    });
    ui.dialog("abort").title("中止合并").children(|ui| {
        branch_line(ui, s.repo.current(), "将尝试把 ", " 恢复到合并前。");
        ui.text("已做的冲突处理和合并期间的修改可能会丢失，请先备份需要保留的内容。")
            .w_fill()
            .text_color(RED);
        if buttons(
            ui,
            "abort",
            "中止合并",
            s.locked() || s.repo.current().merge.is_none(),
        ) {
            s.request(Job::Write(Action::AbortMerge));
        }
    });
    ui.dialog("discard").title("丢弃未暂存修改").children(|ui| {
        if let Some(plan) = &s.forms.discard {
            ui.text(&plan.file.path)
                .font_semibold()
                .w_fill()
                .selectable();
            ui.text("将用暂存区的版本恢复这个文件，保留已暂存的内容和其他文件。")
                .w_fill();
            ui.text("该文件未暂存的修改将永久丢失。")
                .w_fill()
                .text_color(RED);
            if buttons(ui, "discard", "确认丢弃", s.locked()) {
                s.request(Job::Write(Action::Discard(plan.clone())));
            }
        }
    });
    ui.dialog("stash").title("贮藏更改").children(|ui| {
        let status = &s.repo.status;
        let count = status.work.iter().filter(|f| f.code == '?').count();
        branch_line(
            ui,
            &status.head,
            "",
            format_args!(
                "   ·   已暂存 {}   ·   未暂存 {}",
                status.staged.len(),
                status.work.len()
            ),
        );
        ui.text_input(&mut s.forms.stash_message)
            .autofocus()
            .w_fill()
            .placeholder("贮藏说明（可选）");
        ui.checkbox(
            &mut s.forms.untracked,
            format_args!("包含未跟踪文件（{count}）"),
        );
        let blocker = status.stash_blocker(s.forms.untracked);
        ui.text(blocker.unwrap_or("贮藏后会从工作区移走这些更改。可在左侧贮藏列表中右键恢复。"))
            .w_fill()
            .muted();
        if buttons(ui, "stash", "贮藏", blocker.is_some() || s.locked()) {
            s.open[3] = true;
            s.request(Job::Write(Action::Stash {
                message: s.forms.stash_message.clone(),
                untracked: s.forms.untracked,
            }));
        }
    });
    ui.dialog("apply").title("恢复贮藏").children(|ui| {
        let choices: Vec<_> = s
            .repo
            .refs
            .iter()
            .filter(|r| r.group == 3)
            .map(|r| (r.oid.clone(), r.name.as_str()))
            .collect();
        if choices.is_empty() {
            ui.text("当前仓库没有贮藏。").muted();
        } else {
            ui.combobox(&mut s.forms.stash_oid, &choices)
                .placeholder("选择贮藏")
                .w_fill();
        }
        let entry = s
            .repo
            .refs
            .iter()
            .find(|r| r.group == 3 && r.oid == s.forms.stash_oid);
        if let Some(r) = entry {
            ui.text(&r.name).w_fill().text_color(BLUE);
        }
        ui.checkbox(&mut s.forms.restore_index, "同时恢复原来的暂存状态");
        branch_line(ui, s.repo.current(), "应用到 ", "，原贮藏将保留。").muted();
        let dirty = !s.repo.status.can_apply_stash();
        if dirty {
            ui.text("请先提交或贮藏本地修改，再恢复贮藏。")
                .w_fill()
                .text_color(RED);
        }
        if buttons(ui, "apply", "恢复", dirty || entry.is_none() || s.locked())
            && let Some(entry) = entry
        {
            s.request(Job::Write(Action::ApplyStash {
                entry: entry.clone(),
                index: s.forms.restore_index,
            }));
        }
    });
}
