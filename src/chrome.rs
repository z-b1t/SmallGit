use super::*;

#[cfg(windows)]
pub fn title_bar(ui: &mut Ui<'_>, title: &str) {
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
            ui.text(title).text_color(WHITE).w_fill().truncate();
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
                        .tooltip(name)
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

pub fn browse(ui: &mut Ui<'_>) {
    ui.show_file_dialog(
        "folder",
        cpui::FileDialog::open_folder().title("打开本地 Git 仓库"),
    );
}

#[derive(Clone, Copy)]
enum Tool {
    Open,
    Commit,
    Remote(Network),
    Branch,
    Refresh,
    Folder,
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
        Tool::Open => browse(ui),
        Tool::About => ui.open_dialog("about"),
        Tool::Close => {
            let recent = std::mem::take(&mut s.recent);
            *s = State::default();
            s.recent = recent;
        }
        Tool::Copy => ui.copy_text(s.repo.root.display()),
        Tool::Work => {
            s.files_only = true;
            s.select(None);
        }
        Tool::History => s.files_only = false,
        Tool::Commit => {
            s.files_only = true;
            s.select(None);
            ui.open_dialog("commit");
        }
        Tool::Branch => {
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
            let available = s.ready() || matches!(tool, Tool::Open | Tool::About);
            if ui.menu_item(name).disabled(!available).clicked() {
                run(ui, s, tool);
            }
        }
    });
}

pub fn top(ui: &mut Ui<'_>, s: &mut State) {
    use Network::*;
    use Tool::*;
    ui.row().h(32).w_fill().px(12).bg(HEADER).children(|ui| {
        ui.row().gap(7).pr(14).children(|ui| {
            ui.icon(I::GitBranch).size(19).text_color(WHITE);
            ui.text("GitTools")
                .font_bold()
                .text_size(14)
                .text_color(WHITE);
        });
        menu(
            ui,
            s,
            "文件",
            &[("打开仓库…   Ctrl+O", Open), ("关闭仓库", Close)],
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
                ("复制仓库路径", Copy),
                ("创建或切换分支…", Branch),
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
            ],
        );
        menu(ui, s, "帮助", &[("关于 GitTools", About)]);
        if s.ready() {
            ui.spacer();
            ui.text(s.repo.root.display())
                .w(360)
                .text_align(cpui::Align::End)
                .truncate()
                .text_color(Color::hex(0xdbeaff))
                .text_size(12);
        }
    });
    if !s.ready() {
        return;
    }
    ui.row()
        .h(30)
        .w_fill()
        .px(9)
        .gap(9)
        .bg(HEADER)
        .children(|ui| {
            ui.row()
                .h(28)
                .self_end()
                .px(10)
                .gap(9)
                .bg(PANEL)
                .rounded_t(4)
                .children(|ui| {
                    ui.icon(I::FolderOpen).size(15).text_color(BLUE);
                    ui.text(s.repo.name()).font_semibold().w(131).truncate();
                    let (_, close) = ui
                        .row()
                        .size(18, 18)
                        .center()
                        .rounded(3)
                        .hover(|s| s.bg(LINE))
                        .children_with_response(|ui| {
                            ui.icon(I::Close).size(13);
                        });
                    if close.clicked() {
                        run(ui, s, Close);
                    }
                });
            let (_, add) = ui
                .row()
                .size(22, 22)
                .rounded(3)
                .center()
                .hover(|s| s.bg(BLUE))
                .children_with_response(|ui| {
                    ui.icon(I::Plus).size(18).text_color(WHITE);
                });
            ui.tooltip(&add, "打开其他仓库");
            if add.clicked() {
                run(ui, s, Open);
            }
        });
    ui.row().h(58).px(10).w_fill().bg(PANEL).children(|ui| {
        for (icon, name, tool) in [
            (I::Commit, "提交", Commit),
            (I::ArrowDown, "拉取", Remote(Pull)),
            (I::ArrowUp, "推送", Remote(Push)),
            (I::Download, "获取", Remote(Fetch)),
            (I::GitBranch, "分支", Branch),
            (I::Refresh, "刷新", Refresh),
            (I::FolderOpen, "文件夹", Folder),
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
                    ui.icon(icon).size(21).text_color(BLUE);
                    ui.text(name).text_size(12);
                });
            if btn.clicked() {
                run(ui, s, tool);
            }
        }
    });
    rule(ui);
}

pub fn welcome(ui: &mut Ui<'_>, s: &mut State) {
    ui.column().fill().center().children(|ui| {
        ui.column().w(540).gap(14).children(|ui| {
            ui.row().gap(14).children(|ui| {
                ui.row()
                    .size(50, 50)
                    .bg(BLUE)
                    .rounded(10)
                    .center()
                    .children(|ui| {
                        ui.icon(I::GitBranch).size(32).text_color(WHITE);
                    });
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
                    browse(ui);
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
            if !s.recent.is_empty() {
                ui.row().pt(14).children(|ui| {
                    ui.text("最近打开").font_semibold().text_color(MUTED);
                });
                rule(ui);
                ui.column().w_fill().children(|ui| {
                    let mut next = None;
                    for path in &s.recent {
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
        ui.scroll().fill().pt(6).children(|ui| {
            for (k, (icon, title)) in [
                (I::GitBranch, "分支"),
                (I::Tag, "标签"),
                (I::Cloud, "远程"),
                (I::Archive, "贮藏"),
            ]
            .into_iter()
            .enumerate()
            {
                let count = s.repo.refs.iter().filter(|r| r.group == k).count();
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
                if !s.open[k] {
                    continue;
                }
                let mut next = None;
                for r in s.repo.refs.iter().filter(|r| r.group == k) {
                    let head = k == 0 && r.name == s.repo.current().branch;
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
                                .w_fill()
                                .truncate()
                                .text_color(if head || active { BLUE } else { INK });
                        });
                    ui.tooltip(&entry, format_args!("查看 {} 的历史", r.name));
                    if entry.clicked() {
                        next = Some(r.key.clone());
                    }
                }
                if let Some(key) = next {
                    s.scope_ref(Some(key));
                }
            }
        });
    });
}
pub fn footer(ui: &mut Ui<'_>, s: &State) {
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
                ui.text(s.repo.current().label()).w(155).truncate();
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
                if s.network_running() && ui.button("停止").small().outline().clicked() {
                    s.stop();
                }
            } else if s.ready() {
                ui.text("F5 刷新");
            } else {
                ui.text("Ctrl+O 打开仓库");
            }
        });
}
