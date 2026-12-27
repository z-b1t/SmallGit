use super::*;

type RefGroup = (I, &'static str, &'static [(&'static str, usize)]);

pub fn top(ui: &mut Ui<'_>, state: &mut View) {
    let header = Color::hex(0x0b489f);
    ui.row()
        .h(30)
        .w_fill()
        .px(13)
        .gap(20)
        .bg(header)
        .text_color(WHITE)
        .children(|ui| {
            ui.row().gap(6).children(|ui| {
                ui.icon(I::GitBranch).size(18);
                ui.text("SmallGit").font_bold().text_size(14);
            });
            for menu in ["文件", "编辑", "查看", "仓库", "操作", "工具", "帮助"] {
                ui.text(menu);
            }
            ui.spacer();
            ui.text("界面预览  ·  示例数据")
                .text_color(Color::hex(0xd8eaff))
                .text_size(12);
        });
    ui.row()
        .h(30)
        .w_fill()
        .px(9)
        .gap(12)
        .bg(header)
        .items_center()
        .children(|ui| {
            ui.row()
                .h(28)
                .self_end()
                .px(12)
                .gap(8)
                .bg(PANEL)
                .rounded_t(4)
                .children(|ui| {
                    ui.icon(I::FolderOpen).size(15).text_color(BLUE);
                    ui.text("TapTap").font_semibold();
                    ui.column().w(14).children(|_| {});
                    ui.icon(I::Close).size(13).text_color(MUTED);
                });
            ui.icon(I::Plus).size(17).text_color(WHITE);
        });
    ui.row().h(59).w_fill().px(9).bg(PANEL).children(|ui| {
        for (icon, name) in [
            (I::Commit, "提交"),
            (I::ArrowDown, "拉取"),
            (I::ArrowUp, "推送"),
            (I::Refresh, "获取"),
            (I::GitBranch, "分支"),
            (I::Sync, "合并"),
            (I::Archive, "贮藏"),
            (I::Tag, "标签"),
            (I::FolderOpen, "文件夹"),
            (I::Settings, "设置"),
        ] {
            if name == "文件夹" {
                ui.spacer();
            }
            if name == "分支" || name == "拉取" {
                ui.column().w(1).h(33).mx(7).bg(LINE).children(|_| {});
            }
            let (_, btn) = ui
                .column()
                .w(56)
                .h(53)
                .gap(3)
                .center()
                .rounded(4)
                .hover(|s| s.bg(HOVER))
                .children_with_response(|ui| {
                    ui.icon(icon).size(21).text_color(BLUE);
                    ui.text(name).text_size(12);
                });
            if btn.clicked() {
                if name == "提交" {
                    state.files_only = true;
                    state.row = 0;
                }
                ui.toast(format_args!("「{name}」为界面演示，未连接 Git"));
            }
        }
    });
    rule(ui);
}

pub fn sidebar(ui: &mut Ui<'_>, state: &mut View) {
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
            let chosen = state.files_only == files;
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
                .when(!chosen, |r| r.hover(|s| s.bg(HOVER)))
                .children_with_response(|ui| {
                    ui.icon(icon).size(16);
                    ui.text(name);
                    ui.spacer();
                    if files {
                        ui.text(FILES.len()).text_size(12);
                    }
                });
            if button.clicked() {
                state.files_only = files;
                if files {
                    state.row = 0;
                }
            }
        }
        ui.column().h(10).children(|_| {});
        rule(ui);
        ui.scroll().fill().pt(6).children(|ui| {
            let groups: &[RefGroup] = &[
                (
                    I::GitBranch,
                    "分支",
                    &[("master", 1), ("feature/inventory", 3)],
                ),
                (I::Tag, "标签", &[("v0.8.0", 8)]),
                (I::Cloud, "远程", &[("origin/master", 1)]),
                (I::Archive, "贮藏", &[]),
            ];
            for (k, &(icon, title, refs)) in groups.iter().enumerate() {
                let (_, toggle) = ui
                    .row()
                    .h(32)
                    .w_fill()
                    .px(11)
                    .gap(7)
                    .hover(|s| s.bg(HOVER))
                    .children_with_response(|ui| {
                        ui.icon(if state.open[k] {
                            I::ChevronDown
                        } else {
                            I::ChevronRight
                        })
                        .size(13);
                        ui.icon(icon).size(16).text_color(MUTED);
                        ui.text(title).font_semibold();
                        ui.spacer();
                        ui.text(refs.len()).text_size(12).text_color(MUTED);
                    });
                if toggle.clicked() {
                    state.open[k] = !state.open[k];
                }
                if state.open[k] {
                    if refs.is_empty() {
                        ui.row().pl(40).h(26).children(|ui| {
                            ui.text("暂无贮藏").muted();
                        });
                    }
                    for &(name, row) in refs {
                        let (_, entry) = ui
                            .row()
                            .h(27)
                            .pl(35)
                            .pr(6)
                            .gap(7)
                            .w_fill()
                            .hover(|s| s.bg(HOVER))
                            .children_with_response(|ui| {
                                if name == "master" {
                                    ui.icon(I::Check).size(14).text_color(BLUE);
                                    ui.text(name).font_semibold().text_color(BLUE);
                                } else {
                                    ui.column().w(14).children(|_| {});
                                    ui.text(name).w_fill().truncate();
                                }
                            });
                        if entry.clicked() {
                            state.files_only = false;
                            state.query.clear();
                            state.row = row;
                            state.jump = true;
                        }
                    }
                }
            }
        });
    });
}
