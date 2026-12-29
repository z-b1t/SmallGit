use super::*;
mod branch;
mod discard;
mod network;
mod repository;
mod stash;
mod worktree;
pub use discard::open_discard;
pub use network::open_network;
pub use stash::open_stash;

// CPUI's standard dialog is a fixed-width, centered panel. Keep its modal input,
// Escape and focus handling, and place the form directly below the toolbar.
fn panel(ui: &mut Ui<'_>, key: &str, title: &str, width: f32, body: impl FnOnce(&mut Ui<'_>)) {
    let palette = colors(ui);
    let (w, _) = ui.window_size();
    let width = width.min(w - 28.);
    let top = (MENU_HEIGHT + TAB_HEIGHT + TOOLBAR_HEIGHT) as f32 + 14.;
    let base = ui.theme();
    let shell = Theme {
        surface: WHITE.alpha(0.),
        border: WHITE.alpha(0.),
        shadow: WHITE.alpha(0.),
        scrim: Color::hex(0x101820).alpha(0.48),
        motion: 0.,
        spacing: 0.,
        ..base
    };
    let controls = Theme {
        spacing: 5.,
        control_height: 26.,
        control_height_sm: 23.,
        border: palette.edge,
        font_size: 13.,
        ..base.with_radius(2)
    };
    ui.with_theme(shell, |ui| {
        ui.dialog(key).children(|ui| {
            ui.with_theme(controls, |ui| {
                ui.overlay(cpui::Place::At((w - width) * 0.5, top))
                    .w(width)
                    .p(9)
                    .gap(7)
                    .bg(palette.surface)
                    .border(1, palette.edge)
                    .shadow_md()
                    .children_with_response(|ui| {
                        ui.row()
                            .h(23)
                            .w_fill()
                            .center()
                            .rounded(3)
                            .bg(palette.shade(0x717d8b, 0x34465e))
                            .children(|ui| {
                                ui.text(title)
                                    .text_color(WHITE)
                                    .font_bold()
                                    .text_size(13)
                                    .truncate();
                            });
                        body(ui);
                    });
            });
        });
    });
}

fn tabs(ui: &mut Ui<'_>, page: &mut usize, options: &[(I, &str)]) {
    let palette = colors(ui);
    ui.row().w_fill().center().gap(1).children(|ui| {
        for (index, &(icon, name)) in options.iter().enumerate() {
            let active = index == *page;
            ui.column()
                .bg(if active {
                    palette.background
                } else {
                    palette.surface
                })
                .gap(0)
                .children(|ui| {
                    if ui.button(name).icon(icon).ghost().clicked() {
                        *page = index;
                    }
                    ui.row()
                        .w_fill()
                        .h(2)
                        .bg(if active { palette.blue } else { palette.edge })
                        .children(|_| {});
                });
        }
    });
}

fn actions(ui: &mut Ui<'_>, key: &str, title: &str, blocked: bool) -> bool {
    let go = ui.button(title).primary().w(90).disabled(blocked).clicked();
    if ui.button("取消").outline().w(74).clicked() {
        ui.close_dialog(key);
    }
    go
}

fn label(ui: &mut Ui<'_>, text: &str, width: u32) {
    ui.text(text).w(width).text_align(cpui::Align::End);
}

#[derive(Default)]
pub struct Forms {
    branch: branch::Form,
    pub worktree: worktree::Form,
    pub removal: Option<git::WorktreeRemoval>,
    network: Option<network::Dialog>,
    pub repository: Option<repository::Form>,
    pub submodule: Option<git::Submodule>,
    pub submodule_url: String,
    pub batch: Option<discard::Form>,
    pub branch_base: Option<String>,
    pub merge: String,
    pub merge_mode: git::MergeMode,
    pub stash_oid: String,
    pub discard: Option<git::DiscardPlan>,
    pub reverse: Option<Action>,
    pub conflict: Option<Box<git::ConflictPlan>>,
    pub stash_message: String,
    stash: stash::Form,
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
pub fn show(ui: &mut Ui<'_>, s: &mut State, tabs: &Tabs) {
    let palette = colors(ui);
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
    ui.dialog("about").title("SmallGit").children(|ui| {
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
    #[cfg(target_os = "macos")]
    {
        ui.dialog("help").title("SmallGit 使用帮助").children(|ui| {
            ui.text("从“文件”菜单打开或克隆仓库，也可以把本地仓库文件夹拖入窗口。").w_fill();
            ui.text("在“文件状态”里选择文件或差异区块并暂存，填写提交说明后提交。只有已暂存的内容会被提交。").w_fill();
            ui.text("在“提交历史”里选择提交查看差异。右键点击分支、提交或文件可查看更多操作。").w_fill();
            ui.text("使用“操作”菜单获取远程更新、拉取或推送提交。").w_fill();
            if ui.button("完成").primary().clicked() {
                ui.close_dialog("help");
            }
        });
        ui.dialog("shortcuts").title("键盘快捷键").children(|ui| {
            for (name, keys) in [
                ("打开仓库", "⌘O"),
                ("显示或隐藏本地仓库", "⌘P"),
                ("文件状态、提交历史、搜索", "⌘1、⌘2、⌘3"),
                ("查找", "⌘F"),
                ("刷新", "⌘R 或 F5"),
                ("保存冲突解决结果", "⌘S"),
                ("设置", "⌘,"),
                ("切换全屏幕", "⌃⌘F"),
                ("关闭标签页", "⌘W"),
                ("关闭窗口", "⇧⌘W"),
                ("退出 SmallGit", "⌘Q"),
            ] {
                ui.row().w_fill().children(|ui| {
                    ui.text(name);
                    ui.spacer();
                    ui.text(keys).muted();
                });
            }
            if ui.button("完成").primary().clicked() {
                ui.close_dialog("shortcuts");
            }
        });
    }
    composer::dialogs(ui, s);
    branch::show(ui, s);
    worktree::show(ui, s, tabs);
    network::show(ui, s);
    repository::show(ui, s);
    discard::show(ui, s);
    ui.dialog("error").title("操作未完成").children(|ui| {
        ui.text(&s.error)
            .text_color(palette.red)
            .selectable()
            .w_fill();
        ui.row().w_fill().justify_end().children(|ui| {
            if s.repo.status.index_lock.is_some()
                && ui
                    .button("处理残留索引锁…")
                    .outline()
                    .disabled(s.locked())
                    .clicked()
            {
                s.error.clear();
                ui.close_dialog("error");
                ui.open_dialog("recover-index");
            }
            if ui.button("关闭").outline().clicked() {
                ui.close_dialog("error");
            }
        });
    });
    ui.dialog("recover-index").title("处理残留索引锁").children(|ui| {
        if s.locked() {
            ui.text("正在检查索引锁…");
            return;
        }
        if let Some(lock) = &s.repo.status.index_lock {
            ui.text(lock.path().to_string_lossy().replace('/', std::path::MAIN_SEPARATOR_STR))
                .selectable().w_fill();
            ui.text("确认后会检查 Git 进程和文件占用。检查通过后，将锁文件改名备份，保留暂存区和工作区内容。").w_fill();
            ui.text(format_args!("同目录备份文件   {}", lock.backup_name())).selectable().w_fill().muted();
            if buttons(ui, "recover-index", "备份并解除锁定", false) {
                s.request(Job::Write(Action::RecoverIndexLock(lock.clone())));
            }
            return;
        }
        ui.text("当前仓库没有发现 index.lock 文件。");
        if ui.button("关闭").outline().clicked() {
            ui.close_dialog("recover-index");
        }
    });
    conflicts(ui, s);
}

fn conflicts(ui: &mut Ui<'_>, s: &mut State) {
    let palette = colors(ui);
    use git::ConflictOp::*;
    ui.dialog("resolved").title("已解决的冲突").children(|ui| {
        let status = s.repo.status.clone();
        let paths: Vec<_> = status.resolved.keys().collect();
        ui.text("以下文件仍有 Git 冲突记录，包含与 HEAD 相同的解决结果。")
            .w_fill();
        ui.list(paths.len())
            .fill()
            .h((paths.len().min(8) * 30) as u32)
            .row_height(30)
            .show(|ui, i| {
                ui.row().fill().gap(8).children(|ui| {
                    ui.text(paths[i]).w_fill().truncate().selectable();
                    if ui.button(Unresolve.label()).small().outline().clicked() {
                        ui.close_dialog("resolved");
                        s.request(Job::InspectConflict(
                            status.clone(),
                            paths[i].clone(),
                            Unresolve,
                        ));
                    }
                });
            });
        if ui.button("关闭").outline().clicked() {
            ui.close_dialog("resolved");
        }
    });
    if let Some(plan) = &s.forms.conflict {
        let go = ui.dialog("conflict").title(plan.op().label()).children(|ui| {
            ui.text(plan.path()).w_fill().selectable().font_medium();
            if s.repo.current().rebasing {
                ui.text("正在变基。「我的版本」是变基目标及已重放的提交，「他人版本」是当前正在重放的提交。").text_color(palette.red).w_fill();
            }
            let (impact, button) = match plan.op() {
                Ours | Theirs if plan.deletes() => ("选择的一方已删除此文件。将删除工作区文件并暂存删除结果。", "删除并暂存"),
                Ours | Theirs => ("将用所选版本覆盖工作区文件并暂存。当前手工修改会丢失。", "覆盖并暂存"),
                Remerge => ("将覆盖工作区文件，重新生成冲突内容。当前手工修改会丢失，文件仍标记为未解决。", "确认重新合并"),
                Resolve if plan.deletes() => ("工作区文件已删除。将按删除结果解决冲突并暂存。", "确认暂存删除"),
                Resolve => ("请确认已处理所有冲突标记。将暂存此文件当前的内容。", "已解决并暂存"),
                Unresolve => ("将恢复原来的未合并索引，保留工作区当前内容。仅在暂存区的解决结果会丢失，请先备份。", "恢复冲突"),
            };
            ui.text(impact).w_fill();
            buttons(ui, "conflict", button, s.locked())
        });
        if go == Some(true)
            && let Some(plan) = s.forms.conflict.take()
        {
            s.request(Job::Write(Action::Conflict(plan)));
        }
        if !ui.is_dialog_open("conflict") {
            s.forms.conflict = None;
        }
    }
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
    let palette = colors(ui);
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
            ui.text(dest.display())
                .text_color(palette.blue)
                .w_fill()
                .truncate();
        }
        if buttons(ui, "clone", "克隆并打开", blocked) {
            let url = std::mem::take(&mut form.url);
            form.directory.clear();
            s.request(Job::Clone(url, dest));
        }
    });
}

fn operations(ui: &mut Ui<'_>, s: &mut State) {
    let palette = colors(ui);
    if let Some(
        action @ Action::Reverse {
            source: Source::History { oid, .. },
            file,
            hunk,
        },
    ) = &s.forms.reverse
    {
        let confirm = ui.dialog("reverse").title(action.label()).children(|ui| {
            ui.text(file.label()).font_semibold().w_fill().selectable();
            let target = match (file.code, hunk) {
                ('A', _) => "新增了这个文件。回滚将删除它".to_owned(),
                ('D', _) => "删除了这个文件。回滚将恢复它".to_owned(),
                ('R', _) => "重命名了这个文件。回滚将恢复原路径并撤销该次改动".to_owned(),
                (_, Some(n)) => format!("对这个文件的改动中，只撤销第 {n} 个区块"),
                (_, None) => "对这个文件的改动将全部撤销".to_owned(),
            };
            ui.text(format!("提交 {} {target}。", git::short(oid)))
                .w_fill();
            ui.text("结果保留在工作区，暂存区和提交历史保持不变。")
                .w_fill();
            buttons(ui, "reverse", "确认回滚", s.locked())
        });
        if confirm == Some(true) {
            s.request(Job::Write(action.clone()));
        }
        if !ui.is_dialog_open("reverse") {
            s.forms.reverse = None;
        }
    }
    if let Some(target) = &s.forms.submodule {
        let locked = s.locked();
        let delete = ui.dialog("delete-submodule").title("删除子模块").children(|ui| {
            ui.text(&target.path).font_medium().w_fill().selectable();
            ui.text("将移除本地工作目录，在父仓库暂存子模块删除和 .gitmodules 变更。远端仓库会保留。")
                .w_fill();
            buttons(ui, "delete-submodule", "确认删除", locked)
        });
        let save = ui
            .dialog("submodule-url")
            .title("更改子模块源 URL")
            .children(|ui| {
                ui.text(&target.path).font_medium().w_fill().selectable();
                ui.text_input(&mut s.forms.submodule_url)
                    .aria_label("源 URL")
                    .placeholder("输入子模块仓库地址")
                    .autofocus()
                    .w_fill();
                ui.text("将修改 .gitmodules 并同步已初始化的子模块。请在父仓库提交配置变更。")
                    .w_fill()
                    .muted();
                let url = s.forms.submodule_url.trim();
                buttons(
                    ui,
                    "submodule-url",
                    "保存",
                    locked || url.is_empty() || url == target.url,
                )
            });
        let action = match (delete, save) {
            (Some(true), _) => Some(Action::DeleteSubmodule(target.clone())),
            (_, Some(true)) => Some(Action::SetSubmoduleUrl {
                target: target.clone(),
                url: s.forms.submodule_url.trim().into(),
            }),
            _ => None,
        };
        if let Some(action) = action {
            s.request(Job::Write(action));
        }
        if !ui.is_dialog_open("delete-submodule") && !ui.is_dialog_open("submodule-url") {
            s.forms.submodule = None;
        }
    }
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
            .text_color(palette.blue);
        }
        ui.select(&mut s.forms.merge_mode, &preferences::MERGE)
            .w_fill();
        let blocker = status.merge_blocker(git::PullMode::Merge);
        if let Some(reason) = blocker {
            ui.text(reason).w_fill().text_color(palette.red);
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
            .text_color(palette.red);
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
            let note = match plan.batch.has_submodules() {
                true => "子模块将检出父仓库暂存区记录的提交。内部已跟踪的修改（含已暂存）将永久丢失，未跟踪文件保留。",
                false => "将用暂存区的版本恢复这个文件，保留已暂存的内容和其他文件。该文件未暂存的修改将永久丢失。",
            };
            ui.text(note).w_fill().text_color(palette.red);
            if buttons(ui, "discard", "确认丢弃", s.locked()) {
                s.request(Job::Write(Action::Discard(plan.clone())));
            }
        }
    });
    stash::show(ui, s);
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
            ui.text(&r.name).w_fill().text_color(palette.blue);
        }
        ui.checkbox(&mut s.forms.restore_index, "同时恢复原来的暂存状态");
        branch_line(ui, s.repo.current(), "应用到 ", "，原贮藏将保留。").muted();
        let dirty = !s.repo.status.can_apply_stash();
        if dirty {
            ui.text("请先提交或贮藏本地修改，再恢复贮藏。")
                .w_fill()
                .text_color(palette.red);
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
