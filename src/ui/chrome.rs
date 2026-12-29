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
fn window_controls(ui: &mut Ui<'_>) {
    let palette = colors(ui);
    ensure_taskbar_icon(ui);
    let maximized = ui.window_maximized();
    let (label, icon) = if maximized {
        ("还原", I::WindowRestore)
    } else {
        ("最大化", I::WindowMaximize)
    };
    let mut caption = ui.theme();
    caption.foreground = WHITE;
    caption.muted = palette.header.mix(WHITE, 0.16);
    caption.control_height = MENU_HEIGHT as f32;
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
    Repository,
    RecoverIndexLock,
    Commit,
    Remote(Network),
    Branch,
    Refresh,
    Folder,
    Editor,
    GitBash,
    Terminal,
    Work,
    History,
    Search,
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
        Tool::Stash => dialogs::open_stash(ui, s),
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
        Tool::Discard => dialogs::open_discard(ui, s),
        Tool::Repository => s.request(Job::Repository),
        Tool::RecoverIndexLock => {
            s.refresh();
            ui.open_dialog("recover-index");
        }
        Tool::About => ui.open_dialog("about"),
        Tool::Close => s.close_tab = true,
        Tool::Copy => ui.copy_text(s.repo.root.display()),
        Tool::Work | Tool::Commit => {
            s.show_files();
            s.editor.focus = matches!(tool, Tool::Commit);
        }
        Tool::History => s.show_history(),
        Tool::Search => s.show_search(),
        Tool::Branch => s.forms.open_branch(ui, None, None),
        Tool::Remote(kind) => dialogs::open_network(ui, s, kind),
        Tool::Refresh => s.refresh(),
        Tool::Editor => external::open(ui, s, external::Open::Editor(None)),
        Tool::GitBash => external::open(ui, s, external::Open::GitBash),
        Tool::Terminal => external::open(ui, s, external::Open::Terminal),
        Tool::Folder => external::open(ui, s, external::Open::Folder),
    }
}
fn menu(ui: &mut Ui<'_>, s: &mut State, title: &str, items: &[(&str, Tool)]) {
    let (_, response) = ui
        .row()
        .px(9)
        .h(26)
        .rounded(3)
        .hover(|r| r.bg(colors::LIGHT.blue))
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

pub fn menu_bar(ui: &mut Ui<'_>, s: &mut State, tabs: &mut Tabs) {
    let palette = colors(ui);
    let bar = ui.row().h(MENU_HEIGHT).w_fill().gap(0).bg(palette.header);
    #[cfg(windows)]
    let bar = bar.drag_window();
    bar.children(|ui| {
        menus(ui, s, tabs);
        #[cfg(windows)]
        window_controls(ui);
    });
}

fn menus(ui: &mut Ui<'_>, s: &mut State, tabs: &mut Tabs) {
    use Network::*;
    use Tool::*;
    let row = ui.row().h(MENU_HEIGHT).w_fill().pl(4).pr(8);
    row.disabled(s.locked()).children(|ui| {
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
                ("搜索   Ctrl+3", Search),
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
                ("仓库设置…", Repository),
                ("处理残留索引锁…", RecoverIndexLock),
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
                ("丢弃更改…", Discard),
            ],
        );
        menu(ui, s, "帮助", &[("关于 SmallGit", About)]);
        let (_, settings) = ui
            .row()
            .px(9)
            .h(26)
            .gap(5)
            .rounded(3)
            .hover(|r| r.bg(colors::LIGHT.blue))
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
}

pub fn toolbar(ui: &mut Ui<'_>, s: &mut State, tabs: &mut Tabs) {
    let palette = colors(ui);
    use Network::*;
    use Tool::*;

    tabs.strip(ui, s);
    if !s.ready() || s.restoring() || s.suspended() {
        return;
    }
    let toolbar = ui.row().h(TOOLBAR_HEIGHT).px(10).w_fill().bg(palette.panel);
    toolbar.disabled(s.locked()).children(|ui| {
        let tools = [
            (I::Commit, "提交", Commit),
            (I::ArrowDown, "拉取", Remote(Pull)),
            (I::ArrowUp, "推送", Remote(Push)),
            (I::Download, "获取", Remote(Fetch)),
            (I::GitBranch, "分支", Branch),
            (I::GitMerge, "合并", Merge),
            (I::Archive, "贮藏", Stash),
            (I::Undo, "丢弃", Discard),
            (I::Settings, "仓库设置", Repository),
            (I::Refresh, "刷新", Refresh),
            (I::Terminal, "Git 命令行", GitBash),
            (I::FolderOpen, "文件夹", Folder),
            (I::FolderPlus, "克隆", CloneRepo),
            (I::PlusCircle, "打开仓库", Open),
        ];
        // Leave room for the two dividers and the toolbar padding at minimum width.
        let width = ((ui.window_size().0 - 50.) / tools.len() as f32).min(66.);
        for (icon, name, tool) in tools {
            if matches!(tool, Repository) {
                ui.spacer();
            }
            if matches!(tool, Remote(Pull) | Branch) {
                ui.column()
                    .w(1)
                    .h(32)
                    .mx(7)
                    .bg(palette.line)
                    .children(|_| {});
            }
            let (_, btn) = ui
                .column()
                .w(width)
                .h(53)
                .gap(3)
                .center()
                .rounded(4)
                .hover(|r| r.bg(palette.hover))
                .children_with_response(|ui| {
                    let (count, badge, glyph) = match tool {
                        Commit if s.repo.status.has_changes() => (
                            s.repo.status.work.len() + s.repo.status.staged.len(),
                            palette.header,
                            I::PlusCircle,
                        ),
                        Remote(Pull) => (s.repo.status.behind, Color::hex(0xd62839), icon),
                        _ => (0, palette.header, icon),
                    };
                    ui.icon(glyph).size(21).text_color(palette.blue);
                    if count != 0 {
                        let label = match tool {
                            Commit if count > 99 => "99+".into(),
                            _ => count.to_string(),
                        };
                        ui.row()
                            .absolute()
                            .left(width * 0.5 + 9.)
                            .top(3)
                            .min_w(15)
                            .h(15)
                            .px(3)
                            .rounded(8)
                            .bg(badge)
                            .center()
                            .children(|ui| {
                                ui.text(label).text_size(10).text_color(WHITE).font_bold();
                            });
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
        ui.row().h(36).disabled(s.locked()).px(12).gap(10).w_fill().bg(palette.shade(0xfff5dd, 0x473820)).children(|ui|{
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
            .bg(palette.shade(0xfff5dd, 0x473820))
            .children(|ui| {
                ui.icon(I::GitMerge).size(16);
                ui.text(if s.repo.status.conflicts > 0 {
                    "正在合并，选中冲突文件后可在右侧预览中逐块解决。"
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
    let palette = colors(ui);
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
                    ui.text("最近打开")
                        .font_semibold()
                        .text_color(palette.muted);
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
                            .hover(|s| s.bg(palette.hover))
                            .children_with_response(|ui| {
                                ui.icon(I::Folder).size(17).text_color(palette.blue);
                                ui.text(path.file_name().unwrap_or_default().to_string_lossy())
                                    .font_medium()
                                    .w(148)
                                    .truncate();
                                ui.text(path.display())
                                    .text_size(12)
                                    .text_color(palette.muted)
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
pub struct RefRow {
    index: usize,
    depth: usize,
    end: usize,
}

fn submodule_tree(
    tree: &mut cpui::TreeUi<'_, '_, String>,
    mut modules: &[git::Submodule],
    start: usize,
    forms: &mut dialogs::Forms,
    clicked: &mut Option<(String, bool)>,
) {
    while let Some(module) = modules.first() {
        let name = &module.path[start..];
        if let Some((folder, _)) = name.split_once('/') {
            let prefix = &module.path[..=start + folder.len()];
            let count = modules
                .iter()
                .take_while(|m| m.path.starts_with(prefix))
                .count();
            tree.item(prefix.into(), folder)
                .default_open(true)
                .children(|tree| {
                    submodule_tree(tree, &modules[..count], prefix.len(), forms, clicked);
                });
            modules = &modules[count..];
            continue;
        }
        let label = match (module.pending, module.behind) {
            (0, 0) => name.to_owned(),
            (pending, 0) => format!("●{pending}  {name}"),
            (0, behind) => format!("↓{behind}  {name}"),
            (pending, behind) => format!("●{pending}  ↓{behind}  {name}"),
        };
        let entry = tree.item(module.path.clone(), label).show();
        if module.pending > 0 || module.behind > 0 {
            tree.ui().tooltip(
                &entry,
                format_args!(
                    "{} · 待提交 {} 个文件 · 可拉取 {} 个提交",
                    module.path, module.pending, module.behind
                ),
            );
        }
        if entry.secondary_clicked() || entry.submitted() {
            *clicked = Some((module.path.clone(), entry.submitted()));
        }
        tree.ui().context_menu(&entry).children(|ui| {
            if ui
                .menu_item(format_args!("打开 {name}"))
                .icon(I::FolderOpen)
                .clicked()
            {
                *clicked = Some((module.path.clone(), true));
            }
            if ui
                .menu_item(format_args!("删除 {name}…"))
                .icon(I::Trash)
                .danger()
                .clicked()
            {
                forms.submodule = Some(module.clone());
                ui.open_dialog("delete-submodule");
            }
            if ui.menu_item("更改源 URL…").icon(I::Edit).clicked() {
                forms.submodule = Some(module.clone());
                forms.submodule_url.clone_from(&module.url);
                ui.open_dialog("submodule-url");
            }
        });
        modules = &modules[1..];
    }
}

fn worktree_tools(ui: &mut Ui<'_>, tree: &git::Worktree, job: &mut Option<Job>) {
    for (label, icon, tool) in [
        ("在文件夹中查看", I::FolderOpen, external::Open::Folder),
        ("在外部编辑器中打开", I::Code, external::Open::Editor(None)),
        ("在终端中打开", I::Terminal, external::Open::Terminal),
    ] {
        if ui.menu_item(label).icon(icon).clicked() {
            *job = Some(Job::External(tool, tree.path.clone()));
        }
    }
}

fn worktree_row(ui: &mut Ui<'_>, tree: &git::Worktree, current: bool, job: &mut Option<Job>) {
    let palette = colors(ui);
    let (_, entry) = ui
        .row()
        .h(27)
        .pl(31)
        .pr(8)
        .gap(6)
        .w_fill()
        .hover(|r| r.bg(palette.hover))
        .children_with_response(|ui| {
            let (icon, color) = match (current, tree.prunable) {
                (true, _) => (I::Check, palette.blue),
                (_, true) => (I::Warning, palette.red),
                _ => (I::Folder, palette.muted),
            };
            ui.icon(icon).size(14).text_color(color);
            ui.text(tree.label())
                .w_fill()
                .truncate()
                .when(current, |t| t.font_bold().text_color(palette.blue));
            if tree.main {
                ui.text("主").text_size(12).muted();
            }
            if tree.locked {
                ui.icon(I::Lock).size(13).text_color(palette.muted);
            }
            if tree.prunable {
                ui.text("失效").text_size(12).text_color(palette.red);
            }
        });
    ui.tooltip(&entry, tree.path.display());
    if entry.double_clicked() && !current && !tree.prunable {
        *job = Some(Job::OpenWorktree(tree.path.clone()));
    }
    ui.context_menu(&entry).children(|ui| {
        if !tree.prunable {
            if ui
                .menu_item("打开工作树")
                .icon(I::ListTree)
                .disabled(current)
                .clicked()
            {
                *job = Some(Job::OpenWorktree(tree.path.clone()));
            }
            worktree_tools(ui, tree, job);
            ui.menu_separator();
        }
        if ui.menu_item("复制路径").icon(I::Copy).clicked() {
            ui.copy_text(tree.path.display());
        }
        if tree.main {
            return;
        }
        if tree.prunable {
            if ui.menu_item("清理失效工作树…").icon(I::Trash).clicked() {
                ui.open_dialog("prune-worktrees");
            }
            return;
        }
        let (label, icon) = match tree.locked {
            true => ("解锁工作树", I::Unlock),
            false => ("锁定工作树", I::Lock),
        };
        if ui.menu_item(label).icon(icon).clicked() {
            *job = Some(Job::Write(Action::SetWorktreeLock(tree.clone())));
        }
        ui.menu_separator();
        if ui
            .menu_item("移除工作树…")
            .icon(I::Trash)
            .danger()
            .disabled(current || tree.locked)
            .clicked()
        {
            *job = Some(Job::InspectWorktree(tree.clone()));
        }
    });
}

pub fn sidebar(ui: &mut Ui<'_>, s: &mut State) {
    let palette = colors(ui);
    ui.column().fill().bg(palette.panel).children(|ui| {
        ui.row()
            .h(38)
            .px(15)
            .gap(8)
            .text_color(palette.muted)
            .children(|ui| {
                ui.icon(I::Layers).size(16);
                ui.text("工作区").font_semibold();
            });
        for (icon, name, tool, chosen) in [
            (I::FileGit, "文件状态", Tool::Work, s.files_only),
            (
                I::History,
                "提交历史",
                Tool::History,
                !s.files_only && !s.search.open,
            ),
            (I::Search, "搜索", Tool::Search, s.search.open),
        ] {
            let (_, button) = ui
                .row()
                .mx(7)
                .h(29)
                .w_fill()
                .rounded(3)
                .px(12)
                .gap(10)
                .bg(if chosen {
                    palette.select
                } else {
                    palette.panel
                })
                .text_color(if chosen { WHITE } else { palette.ink })
                .when(!chosen, |r| r.hover(|t| t.bg(palette.hover)))
                .children_with_response(|ui| {
                    ui.icon(icon).size(16);
                    ui.text(name);
                    ui.spacer();
                    if matches!(tool, Tool::Work) {
                        ui.text(s.repo.status.work.len() + s.repo.status.staged.len())
                            .text_size(12);
                    }
                });
            if button.clicked() {
                run(ui, s, tool);
            }
        }
        ui.column().h(10).children(|_| {});
        rule(ui);
        if s.groups.iter().map(Vec::len).sum::<usize>() != s.repo.refs.len() {
            s.groups = Default::default();
            s.ref_rows = Default::default();
            for (i, reference) in s.repo.refs.iter().enumerate() {
                s.groups[reference.group].push(i);
            }
        }
        for (group, rows) in s.ref_rows.iter_mut().enumerate() {
            if rows.is_empty() {
                let mut previous = "";
                'refs: for &index in &s.groups[group] {
                    let r = &s.repo.refs[index];
                    let mut depth = 0;
                    if group != 3 {
                        for (end, _) in r.name.match_indices('/') {
                            let prefix = &r.name[..=end];
                            if !previous.starts_with(prefix) {
                                rows.push(RefRow { index, depth, end });
                            }
                            if s.folded_refs
                                .contains(&r.key[..r.key.len() - r.name.len() + end + 1])
                            {
                                previous = &r.name;
                                continue 'refs;
                            }
                            depth += 1;
                        }
                    }
                    rows.push(RefRow {
                        index,
                        depth,
                        end: r.name.len(),
                    });
                    previous = &r.name;
                }
            }
        }
        let headers = [
            (I::GitBranch, "分支"),
            (I::Tag, "标签"),
            (I::Cloud, "远程"),
            (I::Archive, "贮藏"),
            (I::ListTree, "工作树"),
            (I::Folders, "子模块"),
        ];
        // Keep row mapping fixed for the current frame even when a click
        // collapses a group. CPUI measures the 32px headers as they enter view.
        let modules = &s.repo.submodules;
        let trees = &s.repo.worktrees;
        let lengths: [usize; 6] = std::array::from_fn(|i| {
            if !s.open[i] {
                return 1;
            }
            if i == 4 {
                return 1 + trees.len() + usize::from(s.repo.worktree_error.is_some());
            }
            if i == 5 {
                return 1 + usize::from(!modules.is_empty() || s.repo.submodule_error.is_some());
            }
            1 + s.ref_rows[i].len()
        });
        let mut toggle_folder = None;
        let mut next = None;
        let mut checkout = None;
        let mut module_click = None;
        let mut job = None;
        let target = s.repo.target().map(|r| &r.key);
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
                        let count = match k {
                            4 => trees.len(),
                            5 => modules.len(),
                            _ => s.groups[k].len(),
                        };
                        let (icon, title) = headers[k];
                        let (_, toggle) = ui
                            .row()
                            .h(32)
                            .w_fill()
                            .px(11)
                            .gap(7)
                            .hover(|r| r.bg(palette.hover))
                            .children_with_response(|ui| {
                                ui.icon(if s.open[k] {
                                    I::ChevronDown
                                } else {
                                    I::ChevronRight
                                })
                                .size(13);
                                ui.icon(icon).size(16).text_color(palette.muted);
                                ui.text(title).font_semibold();
                                ui.spacer();
                                ui.text(count).text_size(12).text_color(palette.muted);
                                if k == 4
                                    && ui
                                        .button("")
                                        .icon(I::Plus)
                                        .small()
                                        .ghost()
                                        .aria_label("创建工作树")
                                        .tooltip("创建工作树")
                                        .disabled(s.repo.worktree_error.is_some())
                                        .clicked()
                                {
                                    s.forms.open_worktree(ui, &s.repo, None, None);
                                }
                            });
                        if k == 4 {
                            ui.context_menu(&toggle).children(|ui| {
                                if ui
                                    .menu_item("创建工作树…")
                                    .icon(I::Plus)
                                    .disabled(s.repo.worktree_error.is_some())
                                    .clicked()
                                {
                                    s.forms.open_worktree(ui, &s.repo, None, None);
                                }
                                if ui
                                    .menu_item("清理失效工作树…")
                                    .icon(I::Trash)
                                    .disabled(!trees.iter().any(|t| t.prunable))
                                    .clicked()
                                {
                                    ui.open_dialog("prune-worktrees");
                                }
                            });
                        }
                        if toggle.clicked() {
                            s.open[k] = !s.open[k];
                        }
                        return;
                    }
                    if k == 4 {
                        if let Some(error) = &s.repo.worktree_error {
                            ui.text(error).w_fill().text_color(palette.red);
                            return;
                        }
                        let tree = &trees[row - 1];
                        ui.key(&tree.path, |ui| {
                            worktree_row(
                                ui,
                                tree,
                                library::same_path(&s.repo.root, &tree.path),
                                &mut job,
                            );
                        });
                        return;
                    }
                    if k == 5 {
                        ui.column().w_fill().pl(24).pr(8).children(|ui| {
                            if let Some(error) = &s.repo.submodule_error {
                                ui.text(error).w_fill().text_color(palette.red);
                                return;
                            }
                            ui.tree(&mut s.selected_module).children(|tree| {
                                submodule_tree(tree, modules, 0, &mut s.forms, &mut module_click);
                            });
                        });
                        return;
                    }
                    let item = &s.ref_rows[k][row - 1];
                    let r = &s.repo.refs[item.index];
                    let path = &r.name[..item.end];
                    let name = match item.depth {
                        0 => path,
                        _ => path.rsplit('/').next().unwrap(),
                    };
                    let indent = 31 + item.depth as i32 * 16;
                    if item.end < r.name.len() {
                        let key = &r.key[..r.key.len() - r.name.len() + item.end + 1];
                        let arrow = match s.folded_refs.contains(key) {
                            true => I::ChevronRight,
                            false => I::ChevronDown,
                        };
                        ui.key(key, |ui| {
                            let (_, folder) = ui
                                .row()
                                .h(27)
                                .pl(indent)
                                .pr(8)
                                .gap(6)
                                .w_fill()
                                .hover(|r| r.bg(palette.hover))
                                .children_with_response(|ui| {
                                    ui.icon(arrow).size(14).text_color(palette.muted);
                                    ui.text(name).w_fill().truncate();
                                });
                            if folder.clicked() {
                                toggle_folder = Some(key.to_owned());
                            }
                        });
                        return;
                    }
                    ui.key(&r.key, |ui| {
                        let head = r.is_current_branch(s.repo.current());
                        let occupied = (k == 0 && !head)
                            .then(|| s.repo.branch_worktree(&r.name))
                            .flatten();
                        let active = !s.search.open && target == Some(&r.key);
                        let (_, entry) = ui
                            .row()
                            .h(27)
                            .pl(indent)
                            .pr(8)
                            .gap(6)
                            .w_fill()
                            .when(active, |u| u.bg(palette.hover))
                            .hover(|r| r.bg(palette.hover))
                            .children_with_response(|ui| {
                                if head {
                                    ui.icon(I::Check).size(14).text_color(palette.blue);
                                } else {
                                    ui.column().w(14).children(|_| {});
                                }
                                ui.text(name)
                                    .aria_label(&r.name)
                                    .when(head, |t| t.font_bold())
                                    .w_fill()
                                    .truncate()
                                    .text_color(if head || active {
                                        palette.blue
                                    } else {
                                        palette.ink
                                    });
                                if let Some(tree) = occupied {
                                    ui.icon(I::ListTree)
                                        .size(14)
                                        .text_color(palette.muted)
                                        .tooltip(tree.path.display());
                                }
                            });
                        if item.depth > 0 {
                            ui.tooltip(&entry, &r.name);
                        }
                        ui.context_menu(&entry).children(|ui| {
                            if k == 2 {
                                let selected = s.repo.remote_branch(r);
                                if ui
                                    .menu_item(format_args!("检出 {}...", r.name))
                                    .icon(I::GitBranch)
                                    .clicked()
                                {
                                    checkout = Some(r.clone());
                                }
                                if ui
                                    .menu_item(format_args!("拉取 {} 到当前分支", r.name))
                                    .icon(I::ArrowDown)
                                    .clicked()
                                {
                                    if let Some((remote, branch)) = selected {
                                        s.forms.pull_from(ui, remote, branch, s.settings.pull);
                                    } else {
                                        ui.toast("无法确认对应的远程仓库，请检查远程名称。")
                                            .danger();
                                    }
                                }
                                ui.menu_separator();
                                if ui.menu_item("与当前对比").icon(I::FileDiff).clicked() {
                                    s.forms.compare(ui, &s.repo, r, &s.settings);
                                }
                                ui.menu_separator();
                                if ui
                                    .menu_item(format_args!("删除 {}", r.name))
                                    .icon(I::Trash)
                                    .danger()
                                    .clicked()
                                {
                                    if let Some((remote, _)) = selected {
                                        s.forms.confirm_remote_delete(ui, remote, r);
                                    } else {
                                        ui.toast("无法确认对应的远程仓库，已停止删除。").danger();
                                    }
                                }
                                ui.menu_separator();
                                let link = s.repo.pull_request_url(r);
                                if ui
                                    .menu_item("创建拉取请求...")
                                    .disabled(link.is_none())
                                    .clicked()
                                    && let Some(url) = link
                                {
                                    composer::open_comparison(ui, &url);
                                }
                                ui.menu_separator();
                            }
                            if ui.menu_item("查看历史").icon(I::History).clicked() {
                                next = Some(r.key.clone());
                            }
                            if let Some(tree) = occupied
                                && !tree.prunable
                            {
                                if ui.menu_item("打开所在工作树").icon(I::ListTree).clicked()
                                {
                                    job = Some(Job::OpenWorktree(tree.path.clone()));
                                }
                                worktree_tools(ui, tree, &mut job);
                            }
                            if matches!(k, 0 | 2)
                                && ui
                                    .menu_item("创建工作树…")
                                    .icon(I::FolderPlus)
                                    .disabled(s.repo.worktree_error.is_some())
                                    .clicked()
                            {
                                s.forms.open_worktree(ui, &s.repo, Some(r), None);
                            }
                            let available = k == 0 && !head && occupied.is_none();
                            if available
                                && ui.menu_item("切换到此分支…").icon(I::GitBranch).clicked()
                            {
                                s.forms.open_branch(ui, None, Some(&r.name));
                            }
                            if matches!(k, 0 | 2)
                                && !head
                                && ui.menu_item("合并到当前分支…").icon(I::GitMerge).clicked()
                            {
                                s.forms.merge.clone_from(&r.key);
                                s.forms.merge_mode = s.settings.merge;
                                ui.open_dialog("merge");
                            }
                            if available
                                && ui
                                    .menu_item("删除本地分支…")
                                    .icon(I::Trash)
                                    .danger()
                                    .clicked()
                            {
                                s.forms.confirm_branch_delete(ui, &r.name);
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
                            return;
                        }
                        if entry.clicked() {
                            next = Some(r.key.clone());
                        }
                    });
                });
        });
        if let Some(key) = toggle_folder {
            if !s.folded_refs.remove(&key) {
                s.folded_refs.insert(key);
            }
            s.ref_rows = Default::default();
        }
        if let Some((path, open)) = module_click {
            if open {
                changes::open_submodule(ui, s, s.repo.root.join(&path));
            }
            s.selected_module = Some(path);
            return;
        }
        if let Some(job) = job {
            s.request(job);
            return;
        }
        if let Some(reference) = checkout {
            let local = match reference.group {
                0 => Some(&reference),
                _ => {
                    let mut tracking = s
                        .repo
                        .refs
                        .iter()
                        .filter(|r| r.group == 0 && r.upstream == reference.key);
                    tracking.next().filter(|_| tracking.next().is_none())
                }
            };
            if let Some(tree) = local
                .filter(|r| !r.is_current_branch(s.repo.current()))
                .and_then(|r| s.repo.branch_worktree(&r.name))
            {
                if tree.prunable {
                    ui.open_dialog("prune-worktrees");
                    return;
                }
                s.request(Job::OpenWorktree(tree.path.clone()));
                return;
            }
            s.request(Job::Write(Action::Checkout(reference)));
            return;
        }
        if let Some(key) = next {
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
    let palette = colors(ui);
    let Some(label) = s.wait_label(ui) else {
        return;
    };
    ui.overlay(cpui::Place::Center)
        .rounded(9)
        .border(1, palette.line)
        .bg(palette.background)
        .shadow_md()
        .px(22)
        .py(17)
        .children(|ui| {
            ui.row().h(30).gap(12).center().children(|ui| {
                ui.row().text_color(palette.blue).children(|ui| {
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
    !s.restoring() && ((!s.files_only && s.commit.is_none()) || !s.ready() || s.network_running())
}

pub fn workspace_height(ui: &Ui<'_>, s: &State) -> f32 {
    // Menu, repository tabs, toolbar and rule above the workspace.
    let top = (MENU_HEIGHT + TAB_HEIGHT + TOOLBAR_HEIGHT + 1) as f32;
    let merge = if s.repo.current().merge.is_some() || s.repo.current().rebasing {
        36.
    } else {
        0.
    };
    let footer = if show_footer(s) { 28. } else { 0. };
    ui.window_size().1 - top - merge - footer
}

pub fn footer(ui: &mut Ui<'_>, s: &State) {
    let palette = colors(ui);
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
        .bg(palette.panel)
        .text_color(palette.muted)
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
                        .text_color(palette.blue);
                }
                divider(ui);
                if let Some(i) = s.commit {
                    ui.text(format_args!("历史提交 {}", git::short(&s.log()[i].oid)));
                } else {
                    ui.text(format_args!(
                        "已暂存 {}    未暂存 {}",
                        status.staged.len(),
                        status.work.len()
                    ));
                }
                if status.conflicts > 0 {
                    ui.text(format_args!("{} 个冲突", status.conflicts))
                        .text_color(palette.red);
                }
            } else {
                ui.text("SmallGit");
            }
            ui.spacer();
            if let Some(label) = s.busy_label() {
                ui.text(format_args!("正在{label}…"))
                    .text_color(palette.blue);
                stop_button(ui, s);
            } else if s.ready() {
                ui.text("F5 刷新");
            } else {
                ui.text("Ctrl+O 打开仓库");
            }
        });
}
