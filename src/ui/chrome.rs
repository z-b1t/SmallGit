use super::*;

#[cfg(windows)]
fn ensure_taskbar_icon(ui: &mut Ui<'_>) {
    use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ICON_BIG, ICON_SMALL, SendMessageW, WM_GETICON, WM_SETICON,
    };

    let Ok(RawWindowHandle::Win32(window)) = ui.window_handle().map(|h| h.as_raw()) else {
        return;
    };
    ui.local_mut(
        "taskbar-icon",
        || None,
        |applied| {
            if *applied == Some(window.hwnd) {
                return;
            }
            // CPUI 0.4.3 sets only ICON_SMALL. winit owns that 128px icon for the
            // window's lifetime. Reuse it for ICON_BIG on the same UI thread.
            let hwnd = window.hwnd.get() as _;
            unsafe {
                let icon = SendMessageW(hwnd, WM_GETICON, ICON_SMALL as usize, 0);
                if icon != 0 {
                    SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, icon);
                    *applied = Some(window.hwnd);
                }
            }
        },
    );
}

#[cfg(windows)]
pub fn title_bar(ui: &mut Ui<'_>, s: &State) {
    ensure_taskbar_icon(ui);
    let maximized = ui.window_maximized();
    let (label, icon) = if maximized {
        ("还原", I::WindowRestore)
    } else {
        ("最大化", I::WindowMaximize)
    };
    ui.row()
        .w_fill()
        .h(TITLE_HEIGHT)
        .pl(12)
        .bg(HEADER)
        .drag_window()
        .children(|ui| {
            if s.ready() && !s.restoring() {
                branch_line(
                    ui,
                    s.repo.current(),
                    format_args!("{}  ·  ", s.repo.name()),
                    "  —  GitTools",
                )
                .text_color(WHITE)
                .truncate();
            } else {
                ui.text("GitTools").text_color(WHITE).w_fill();
            }
            let mut caption = ui.theme();
            caption.foreground = WHITE;
            caption.muted = HEADER.mix(WHITE, 0.16);
            caption.control_height = TITLE_HEIGHT as f32;
            caption.radius = 0.;
            caption.spacing = 0.;
            for (name, glyph) in [("最小化", I::Minus), (label, icon), ("关闭", I::Close)] {
                if glyph == I::Close {
                    caption.muted = Color::hex(0xc42b1c);
                }
                let clicked = ui.with_theme(caption, |ui| {
                    let button = ui
                        .button("")
                        .ghost()
                        .w(46)
                        .icon(glyph)
                        .aria_label(name)
                        .tab_stop(false);
                    if glyph == icon {
                        button.maximize_button().clicked()
                    } else {
                        button.clicked()
                    }
                });
                if clicked {
                    match glyph {
                        I::Minus => ui.minimize_window(),
                        I::Close => ui.request_close(),
                        _ => ui.set_window_maximized(!maximized),
                    }
                }
            }
        });
}

pub fn browse(ui: &mut Ui<'_>, s: &mut State) {
    s.picking_folder = true;
    ui.show_file_dialog(
        "folder",
        cpui::FileDialog::open_folder().title("打开本地 Git 仓库"),
    );
}

#[derive(Clone, Copy)]
enum Tool {
    Open,
    CloneRepo,
    Merge,
    Stash,
    Apply,
    Discard,
    Commit,
    Remote(Network),
    Branch,
    Refresh,
    Folder,
    Editor,
    Terminal,
    Work,
    History,
    About,
    Close,
    Copy,
}
fn run(ui: &mut Ui<'_>, s: &mut State, tool: Tool) {
    if s.locked() {
        return;
    }
    match tool {
        Tool::Open => browse(ui, s),
        Tool::CloneRepo => ui.open_dialog("clone"),
        Tool::Merge => {
            s.forms.merge.clear();
            s.forms.merge_mode = s.settings.merge;
            ui.open_dialog("merge");
        }
        Tool::Stash => ui.open_dialog("stash"),
        Tool::Apply => {
            s.forms.stash_oid = s
                .repo
                .refs
                .iter()
                .find(|r| r.group == 3)
                .map(|r| r.oid.clone())
                .unwrap_or_default();
            ui.open_dialog("apply");
        }
        Tool::Discard => {
            if let Some((Source::Work, _)) = s.selected
                && let Some(f) = s.selected_file().filter(|f| f.can_discard())
            {
                s.request(Job::Inspect(f.clone()));
            } else {
                ui.toast("请在未暂存列表中选择已跟踪的修改或删除文件。");
            }
        }
        Tool::About => ui.open_dialog("about"),
        Tool::Close => s.close_tab = true,
        Tool::Copy => ui.copy_text(s.repo.root.display()),
        Tool::Work | Tool::Commit => {
            s.files_only = true;
            if s.commit.is_some() {
                s.select(None);
            }
            s.editor.focus = matches!(tool, Tool::Commit);
        }
        Tool::History => s.files_only = false,
        Tool::Branch => {
            s.forms.branch_base = None;
            s.branch.clear();
            s.create = true;
            ui.open_dialog("branch");
        }
        Tool::Remote(kind) => {
            s.network = kind;
            let upstream = &s.repo.status.upstream;
            let default = s.repo.remotes.iter().find_map(|r| {
                upstream
                    .strip_prefix(&format!("{r}/"))
                    .map(|name| (r.clone(), name.to_owned()))
            });
            (s.remote, s.destination) = default.unwrap_or_else(|| {
                (
                    s.repo
                        .remotes
                        .iter()
                        .find(|r| *r == "origin")
                        .or(s.repo.remotes.first())
                        .cloned()
                        .unwrap_or_default(),
                    s.repo.current().branch.clone(),
                )
            });
            ui.open_dialog("network");
        }
        Tool::Refresh => s.refresh(),
        Tool::Editor => external::open(ui, s, external::Open::Editor(None)),
        Tool::Terminal => external::open(ui, s, external::Open::Terminal),
        Tool::Folder => {
            #[cfg(windows)]
            let cmd = std::process::Command::new("explorer.exe");
            #[cfg(target_os = "macos")]
            let cmd = std::process::Command::new("open");
            #[cfg(not(any(windows, target_os = "macos")))]
            let cmd = std::process::Command::new("xdg-open");
            let mut cmd = cmd;
            if let Err(e) = cmd.arg(&s.repo.root).spawn() {
                s.error = e.to_string();
                ui.open_dialog("error");
            }
        }
    }
}
fn menu(ui: &mut Ui<'_>, s: &mut State, title: &str, items: &[(&str, Tool)]) {
    let (_, response) = ui
        .row()
        .px(9)
        .h(26)
        .rounded(3)
        .hover(|r| r.bg(BLUE))
        .children_with_response(|ui| {
            ui.text(title).text_color(WHITE);
        });
    ui.dropdown_menu(&response).children(|ui| {
        for &(name, tool) in items {
            let available = matches!(tool, Tool::Open | Tool::CloneRepo | Tool::About)
                || (s.ready()
                    && (!s.suspended()
                        || matches!(
                            tool,
                            Tool::Close | Tool::Refresh | Tool::Copy | Tool::Folder
                        )));
            if ui.menu_item(name).disabled(!available).clicked() {
                run(ui, s, tool);
            }
        }
    });
}

pub fn top(ui: &mut Ui<'_>, s: &mut State, tabs: &mut Tabs) {
    use Network::*;
    use Tool::*;
    let menu_bar = ui.row().h(32).w_fill().px(12).bg(HEADER);
    menu_bar.disabled(s.locked()).children(|ui| {
        ui.row().gap(7).pr(14).children(|ui| {
            ui.image(&APP_ICON).size(20, 20);
            ui.text("GitTools")
                .font_bold()
                .text_size(14)
                .text_color(WHITE);
        });
        menu(
            ui,
            s,
            "文件",
            &[
                ("打开仓库…   Ctrl+O", Open),
                ("克隆仓库…", CloneRepo),
                ("关闭仓库   Ctrl+W", Close),
            ],
        );
        menu(
            ui,
            s,
            "查看",
            &[
                ("文件状态   Ctrl+1", Work),
                ("提交历史   Ctrl+2", History),
                ("刷新   F5", Refresh),
            ],
        );
        menu(
            ui,
            s,
            "仓库",
            &[
                ("在文件夹中查看", Folder),
                ("在外部编辑器中打开", Editor),
                ("在终端中打开", Terminal),
                ("复制仓库路径", Copy),
                ("创建或切换分支…", Branch),
                ("合并分支…", Merge),
            ],
        );
        menu(
            ui,
            s,
            "操作",
            &[
                ("提交…", Commit),
                ("获取…", Remote(Fetch)),
                ("拉取…", Remote(Pull)),
                ("推送…", Remote(Push)),
                ("贮藏更改…", Stash),
                ("恢复贮藏…", Apply),
                ("丢弃所选文件的修改…", Discard),
            ],
        );
        menu(ui, s, "帮助", &[("关于 GitTools", About)]);
        let (_, settings) = ui
            .row()
            .px(9)
            .h(26)
            .gap(5)
            .rounded(3)
            .hover(|r| r.bg(BLUE))
            .children_with_response(|ui| {
                ui.icon(I::Settings).size(15).text_color(WHITE);
                ui.text("设置").text_color(WHITE);
            });
        if settings.clicked() {
            ui.open_dialog("settings");
        }
        ui.spacer();
        if s.ready() {
            ui.text(s.repo.root.display())
                .w(360)
                .text_align(cpui::Align::End)
                .truncate()
                .text_color(Color::hex(0xdbeaff))
                .text_size(12);
        }
        tabs.library.toggle_button(ui, I::Menu, "本地仓库");
    });
    if !s.ready() {
        return;
    }
    tabs.strip(ui, s);
    if s.restoring() || s.suspended() {
        return;
    }
    let toolbar = ui.row().h(58).px(10).w_fill().bg(PANEL);
    toolbar.disabled(s.locked()).children(|ui| {
        for (icon, name, tool) in [
            (I::Commit, "提交", Commit),
            (I::ArrowDown, "拉取", Remote(Pull)),
            (I::ArrowUp, "推送", Remote(Push)),
            (I::Download, "获取", Remote(Fetch)),
            (I::GitBranch, "分支", Branch),
            (I::GitMerge, "合并", Merge),
            (I::Archive, "贮藏", Stash),
            (I::Undo, "丢弃", Discard),
            (I::Refresh, "刷新", Refresh),
            (I::FolderOpen, "文件夹", Folder),
            (I::FolderPlus, "克隆", CloneRepo),
            (I::PlusCircle, "打开仓库", Open),
        ] {
            if matches!(tool, Refresh) {
                ui.spacer();
            }
            if matches!(tool, Remote(Pull) | Branch) {
                ui.column().w(1).h(32).mx(7).bg(LINE).children(|_| {});
            }
            let (_, btn) = ui
                .column()
                .w(66)
                .h(53)
                .gap(3)
                .center()
                .rounded(4)
                .hover(|r| r.bg(HOVER))
                .children_with_response(|ui| {
                    let count = s.repo.status.work.len() + s.repo.status.staged.len();
                    if matches!(tool, Commit) && count != 0 {
                        ui.row().h(21).gap(2).children(|ui| {
                            ui.icon(I::PlusCircle).size(19).text_color(BLUE);
                            ui.row()
                                .h(15)
                                .px(4)
                                .self_start()
                                .rounded(5)
                                .bg(HEADER)
                                .center()
                                .children(|ui| {
                                    ui.text(if count > 99 {
                                        "99+".into()
                                    } else {
                                        count.to_string()
                                    })
                                    .text_size(10)
                                    .text_color(WHITE)
                                    .font_bold();
                                });
                        });
                    } else {
                        ui.icon(icon).size(21).text_color(BLUE);
                    }
                    ui.text(name).text_size(12);
                });
            if btn.clicked() {
                run(ui, s, tool);
            }
        }
    });
    rule(ui);
    if s.repo.current().rebasing {
        ui.row().h(36).disabled(s.locked()).px(12).gap(10).w_fill().bg(Color::hex(0xfff5dd)).children(|ui|{
            ui.icon(I::GitBranch).size(16);
            ui.text("变基进行中。解决冲突并暂存后，在终端运行 git rebase --continue，或用 git rebase --abort 中止。")
                .w_fill().truncate().selectable();
            if ui.button("查看文件").small().outline().clicked() {
                run(ui, s, Work);
            }
            if ui.button("打开终端").small().primary().clicked() {
                run(ui, s, Terminal);
            }
        });
    } else if s.repo.current().merge.is_some() {
        ui.row()
            .h(36)
            .disabled(s.locked())
            .px(12)
            .gap(10)
            .w_fill()
            .bg(Color::hex(0xfff5dd))
            .children(|ui| {
                ui.icon(I::GitMerge).size(16);
                ui.text(if s.repo.status.conflicts > 0 {
                    "正在合并，请在外部解决冲突并逐个暂存。"
                } else {
                    "合并尚未完成，请核对暂存区后提交。"
                })
                .w_fill()
                .truncate();
                if ui.button("查看文件").small().outline().clicked() {
                    run(ui, s, Work);
                }
                if ui
                    .button("完成合并")
                    .small()
                    .primary()
                    .disabled(s.repo.status.conflicts > 0)
                    .clicked()
                {
                    run(ui, s, Commit);
                }
                if ui.button("中止合并…").small().outline().clicked() {
                    ui.open_dialog("abort");
                }
            });
    }
}

pub fn welcome(ui: &mut Ui<'_>, s: &mut State, library: &mut library::Library) {
    ui.column().fill().center().children(|ui| {
        ui.column().w(540).gap(14).children(|ui| {
            ui.row().gap(14).children(|ui| {
                ui.image(&APP_ICON).size(50, 50);
                ui.column().gap(5).children(|ui| {
                    ui.text("打开本地仓库").text_size(22).font_semibold();
                    ui.text("选择 Git 项目目录，或将文件夹拖到窗口。").muted();
                });
            });
            ui.row().w_fill().gap(8).pt(9).children(|ui| {
                let field = ui
                    .text_input(&mut s.input)
                    .w_fill()
                    .icon(I::FolderOpen)
                    .placeholder("仓库路径")
                    .clearable()
                    .response();
                let enter = ui.key_pressed_on(&field, Key::Enter);
                if ui.button("浏览…").outline().clicked() {
                    browse(ui, s);
                }
                if ui.button("克隆…").outline().icon(I::FolderPlus).clicked() {
                    run(ui, s, Tool::CloneRepo);
                }
                if (ui
                    .button("打开仓库")
                    .primary()
                    .disabled(s.input.trim().is_empty())
                    .clicked()
                    || enter)
                    && !s.input.trim().is_empty()
                {
                    s.open_path(PathBuf::from(s.input.trim().trim_matches('"')));
                }
            });
            if !library.is_empty() {
                ui.row().w_fill().pt(14).children(|ui| {
                    ui.text("最近打开").font_semibold().text_color(MUTED);
                    ui.spacer();
                    if ui.button("全部本地仓库   Ctrl+P").ghost().small().clicked() {
                        library.toggle();
                    }
                });
                rule(ui);
                ui.column().w_fill().children(|ui| {
                    let mut next = None;
                    for path in library.recent().take(8) {
                        let (_, r) = ui
                            .row()
                            .w_fill()
                            .h(38)
                            .gap(10)
                            .px(9)
                            .hover(|s| s.bg(HOVER))
                            .children_with_response(|ui| {
                                ui.icon(I::Folder).size(17).text_color(BLUE);
                                ui.text(path.file_name().unwrap_or_default().to_string_lossy())
                                    .font_medium()
                                    .w(148)
                                    .truncate();
                                ui.text(path.display())
                                    .text_size(12)
                                    .text_color(MUTED)
                                    .w_fill()
                                    .truncate();
                            });
                        if r.clicked() {
                            next = Some(path.clone());
                        }
                    }
                    if let Some(path) = next {
                        s.open_path(path);
                    }
                });
            }
        });
    });
}
pub fn sidebar(ui: &mut Ui<'_>, s: &mut State) {
    ui.column().fill().bg(PANEL).children(|ui| {
        ui.row()
            .h(38)
            .px(15)
            .gap(8)
            .text_color(MUTED)
            .children(|ui| {
                ui.icon(I::Layers).size(16);
                ui.text("工作区").font_semibold();
            });
        for (icon, name, files) in [
            (I::FileGit, "文件状态", true),
            (I::History, "提交历史", false),
        ] {
            let chosen = s.files_only == files;
            let (_, button) = ui
                .row()
                .mx(7)
                .h(29)
                .w_fill()
                .rounded(3)
                .px(12)
                .gap(10)
                .bg(if chosen { SELECT } else { PANEL })
                .text_color(if chosen { WHITE } else { INK })
                .when(!chosen, |r| r.hover(|t| t.bg(HOVER)))
                .children_with_response(|ui| {
                    ui.icon(icon).size(16);
                    ui.text(name);
                    ui.spacer();
                    if files {
                        ui.text(s.repo.status.work.len() + s.repo.status.staged.len())
                            .text_size(12);
                    }
                });
            if button.clicked() {
                run(ui, s, if files { Tool::Work } else { Tool::History });
            }
        }
        ui.column().h(10).children(|_| {});
        rule(ui);
        if s.groups.iter().map(Vec::len).sum::<usize>() != s.repo.refs.len() {
            s.groups = Default::default();
            for (i, reference) in s.repo.refs.iter().enumerate() {
                s.groups[reference.group].push(i);
            }
        }
        let headers = [
            (I::GitBranch, "分支"),
            (I::Tag, "标签"),
            (I::Cloud, "远程"),
            (I::Archive, "贮藏"),
        ];
        // Keep row mapping fixed for the current frame even when a click
        // collapses a group. CPUI measures the 32px headers as they enter view.
        let lengths: [usize; 4] =
            std::array::from_fn(|i| 1 + if s.open[i] { s.groups[i].len() } else { 0 });
        let mut next = None;
        let mut checkout = None;
        ui.column().fill().pt(6).children(|ui| {
            ui.list(lengths.iter().sum())
                .estimated_row_height(27)
                .fill()
                .show(|ui, mut row| {
                    let mut k = 0;
                    while row >= lengths[k] {
                        row -= lengths[k];
                        k += 1;
                    }
                    if row == 0 {
                        let count = s.groups[k].len();
                        let (icon, title) = headers[k];
                        let (_, toggle) = ui
                            .row()
                            .h(32)
                            .w_fill()
                            .px(11)
                            .gap(7)
                            .hover(|r| r.bg(HOVER))
                            .children_with_response(|ui| {
                                ui.icon(if s.open[k] {
                                    I::ChevronDown
                                } else {
                                    I::ChevronRight
                                })
                                .size(13);
                                ui.icon(icon).size(16).text_color(MUTED);
                                ui.text(title).font_semibold();
                                ui.spacer();
                                ui.text(count).text_size(12).text_color(MUTED);
                            });
                        if toggle.clicked() {
                            s.open[k] = !s.open[k];
                        }
                        return;
                    }
                    let r = &s.repo.refs[s.groups[k][row - 1]];
                    ui.key(&r.key, |ui| {
                        let head = r.is_current_branch(s.repo.current());
                        let active = s.repo.scope.reference.as_ref() == Some(&r.key);
                        let (_, entry) = ui
                            .row()
                            .h(27)
                            .pl(31)
                            .pr(8)
                            .gap(6)
                            .w_fill()
                            .when(active, |u| u.bg(HOVER))
                            .hover(|r| r.bg(HOVER))
                            .children_with_response(|ui| {
                                if head {
                                    ui.icon(I::Check).size(14).text_color(BLUE);
                                } else {
                                    ui.column().w(14).children(|_| {});
                                }
                                ui.text(&r.name)
                                    .when(head, |t| t.font_bold())
                                    .w_fill()
                                    .truncate()
                                    .text_color(if head || active { BLUE } else { INK });
                            });
                        ui.context_menu(&entry).children(|ui| {
                            if ui.menu_item("查看历史").icon(I::History).clicked() {
                                next = Some(r.key.clone());
                            }
                            if k == 0
                                && !head
                                && ui.menu_item("切换到此分支…").icon(I::GitBranch).clicked()
                            {
                                s.forms.branch_base = None;
                                s.create = false;
                                s.branch.clone_from(&r.name);
                                ui.open_dialog("branch");
                            }
                            if matches!(k, 0 | 2)
                                && !head
                                && ui.menu_item("合并到当前分支…").icon(I::GitMerge).clicked()
                            {
                                s.forms.merge.clone_from(&r.key);
                                s.forms.merge_mode = s.settings.merge;
                                ui.open_dialog("merge");
                            }
                            if k == 3 && ui.menu_item("恢复这条贮藏…").icon(I::Archive).clicked()
                            {
                                s.forms.stash_oid.clone_from(&r.oid);
                                ui.open_dialog("apply");
                            }
                            ui.menu_separator();
                            if ui.menu_item("复制名称").icon(I::Copy).clicked() {
                                ui.copy_text(&r.name);
                            }
                            if ui.menu_item("复制提交 ID").clicked() {
                                ui.copy_text(&r.oid);
                            }
                        });
                        if entry.double_clicked() && matches!(k, 0 | 2) {
                            checkout = Some(r.clone());
                        } else if entry.clicked() {
                            next = Some(r.key.clone());
                        }
                    });
                });
        });
        if let Some(reference) = checkout {
            s.request(Job::Write(Action::Checkout(reference)));
        } else if let Some(key) = next {
            s.scope_ref(Some(key));
        }
    });
}
fn stop_button(ui: &mut Ui<'_>, s: &State) {
    if s.network_running()
        && ui
            .button("停止")
            .small()
            .outline()
            .disabled(s.stopping())
            .clicked()
    {
        s.stop();
    }
}

pub fn progress(ui: &mut Ui<'_>, s: &State) {
    let Some(label) = s.wait_label(ui) else {
        return;
    };
    ui.overlay(cpui::Place::Center)
        .rounded(9)
        .border(1, LINE)
        .bg(WHITE)
        .shadow_md()
        .px(22)
        .py(17)
        .children(|ui| {
            ui.row().h(30).gap(12).center().children(|ui| {
                ui.row().text_color(BLUE).children(|ui| {
                    ui.spinner().size(26).aria_label(label);
                });
                ui.text(format_args!("正在{label}…"))
                    .font_semibold()
                    .text_size(14);
                stop_button(ui, s);
            });
        });
}

fn show_footer(s: &State) -> bool {
    !s.restoring() && (!s.files_only || !s.ready() || s.network_running())
}

pub fn workspace_height(ui: &Ui<'_>, s: &State) -> f32 {
    // Menu, repository tabs, toolbar and rule above the workspace.
    let top = TITLE_HEIGHT as f32 + 32. + 30. + 58. + 1.;
    let merge = if s.repo.current().merge.is_some() || s.repo.current().rebasing {
        36.
    } else {
        0.
    };
    let footer = if show_footer(s) { 28. } else { 0. };
    ui.window_size().1 - top - merge - footer
}

pub fn footer(ui: &mut Ui<'_>, s: &State) {
    if !show_footer(s) {
        return;
    }
    rule(ui);
    ui.row()
        .w_fill()
        .h(27)
        .px(12)
        .gap(7)
        .text_size(12)
        .bg(PANEL)
        .text_color(MUTED)
        .children(|ui| {
            if s.ready() {
                ui.icon(I::GitBranch).size(14);
                let head = s.repo.current();
                ui.text(head.label())
                    .when(!head.branch.is_empty(), |t| t.font_bold())
                    .w(155)
                    .truncate();
                let status = &s.repo.status;
                if !status.upstream.is_empty() {
                    ui.text(format_args!("↑ {}   ↓ {}", status.ahead, status.behind))
                        .text_color(BLUE);
                }
                divider(ui);
                if let Some(i) = s.commit {
                    ui.text(format_args!(
                        "历史提交 {}  ·  只读",
                        git::short(&s.repo.log[i].oid)
                    ));
                } else {
                    ui.text(format_args!(
                        "已暂存 {}    未暂存 {}",
                        status.staged.len(),
                        status.work.len()
                    ));
                }
                if status.conflicts > 0 {
                    ui.text(format_args!("{} 个冲突", status.conflicts))
                        .text_color(RED);
                }
            } else {
                ui.text("GitTools");
            }
            ui.spacer();
            if let Some(label) = s.busy_label() {
                ui.text(format_args!("正在{label}…")).text_color(BLUE);
                stop_button(ui, s);
            } else if s.ready() {
                ui.text("F5 刷新");
            } else {
                ui.text("Ctrl+O 打开仓库");
            }
        });
}
