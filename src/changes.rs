use super::*;
use cpui::Align;

fn status_style(code: char) -> Color {
    match code {
        'A' => TEAL,
        '?' => VIOLET,
        'U' | 'D' => RED,
        'R' | 'C' => BLUE,
        _ => Color::hex(0xb66b00),
    }
}
fn section(ui: &mut Ui<'_>, s: &mut State, source: Source) {
    let count = s.list(&source).len();
    let historical = matches!(source, Source::History { .. });
    let add = source == Source::Work;
    let (title, action) = match source {
        Source::Index => ("已暂存文件", "全部取消暂存"),
        Source::Work => ("未暂存文件", "全部暂存"),
        Source::History { .. } => ("更改的文件", ""),
    };
    ui.row()
        .w_fill()
        .h(30)
        .px(11)
        .gap(7)
        .bg(PANEL)
        .children(|ui| {
            ui.text(format_args!("{title}  ({count})")).font_semibold();
            ui.spacer();
            if !historical && count > 0 && s.repo.status.conflicts == 0 {
                let (_, a) = ui
                    .row()
                    .px(4)
                    .py(2)
                    .rounded(3)
                    .hover(|r| r.bg(HOVER))
                    .children_with_response(|ui| {
                        ui.text(action).text_color(BLUE).text_size(12);
                    });
                if a.clicked() {
                    s.request(Job::Write(Action::Stage { file: None, add }));
                }
            }
        });
    rule(ui);
    if count == 0 {
        center(
            ui,
            if historical && s.busy() {
                "正在读取…"
            } else if historical {
                "该提交未更改文件"
            } else if add {
                "没有未暂存的文件"
            } else {
                "没有已暂存的文件"
            },
        );
        return;
    }
    let mut clicked = None;
    let mut stage = None;
    ui.list(count).row_height(26).fill().show(|ui, i| {
        let f = &s.list(&source)[i];
        let selected = s
            .selected
            .as_ref()
            .is_some_and(|(src, n)| src == &source && *n == i);
        ui.row()
            .fill()
            .pl(10)
            .pr(6)
            .gap(4)
            .bg(if selected {
                Color::hex(0xe0edff)
            } else {
                WHITE
            })
            .when(!selected, |r| r.hover(|t| t.bg(HOVER)))
            .children(|ui| {
                let (_, r) = ui.row().fill().gap(8).children_with_response(|ui| {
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
                });
                if r.hovered() {
                    ui.tooltip(&r, f.label());
                }
                if r.clicked() {
                    clicked = Some(i);
                }
                if !historical {
                    let (_, button) = ui
                        .row()
                        .size(22, 22)
                        .center()
                        .rounded(3)
                        .hover(|r| r.bg(WHITE))
                        .children_with_response(|ui| {
                            ui.icon(if add { I::Plus } else { I::Minus })
                                .size(15)
                                .text_color(BLUE);
                        });
                    ui.tooltip(
                        &button,
                        if add {
                            "暂存文件"
                        } else {
                            "取消暂存，保留工作区内容"
                        },
                    );
                    if button.clicked() {
                        stage = Some(i);
                    }
                }
            });
    });
    if let Some(i) = stage {
        let f = s.list(&source)[i].clone();
        if f.code == 'U' {
            s.choose(source, i);
            ui.open_dialog("conflict");
        } else {
            s.selected = Some((source, i));
            s.patch = Patch::note("正在更新暂存区…");
            s.request(Job::Write(Action::Stage { file: Some(f), add }));
        }
    } else if let Some(i) = clicked {
        s.choose(source, i);
    }
}

fn files(ui: &mut Ui<'_>, s: &mut State, height: &mut f32) {
    if let Some(i) = s.commit {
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
                    .tooltip("复制完整提交 ID")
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
    } else {
        ui.resizable(height)
            .vertical()
            .min(67)
            .min_rest(93)
            .first(|ui| section(ui, s, Source::Index))
            .second(|ui| section(ui, s, Source::Work));
    }
}
fn diff(ui: &mut Ui<'_>, s: &State) {
    let Some(f) = s.selected_file() else {
        center(
            ui,
            if s.busy() {
                "正在读取…"
            } else if s.commit.is_none() {
                "工作区干净，暂无更改"
            } else {
                "没有选中的文件"
            },
        );
        return;
    };
    let patch = &s.patch;
    ui.row()
        .w_fill()
        .h(30)
        .px(11)
        .gap(8)
        .bg(PANEL)
        .children(|ui| {
            ui.icon(I::FileCode).size(16).text_color(BLUE);
            ui.text(&f.path)
                .w_fill()
                .truncate()
                .font_medium()
                .selectable();
            ui.text(match s.selected.as_ref().map(|p| &p.0) {
                Some(Source::Work) => "工作区",
                Some(Source::Index) => "暂存区",
                _ => "只读",
            })
            .text_size(12)
            .muted();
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
    if !patch.note.is_empty() {
        center(ui, &patch.note);
        return;
    }
    let key = (
        &f.path,
        &s.commit,
        s.selected.as_ref().map(|v| matches!(v.0, Source::Index)),
    );
    ui.key(key, |ui| {
        let min_width = patch
            .lines
            .iter()
            .map(|l| l.text.len())
            .max()
            .unwrap_or_default()
            .min(16384) as f32
            * 8.0
            + 135.;
        ui.scroll().both_axes().fill().children(|ui| {
            ui.column().fill().min_w(min_width).children(|ui| {
                ui.list(patch.lines.len())
                    .row_height(21)
                    .fill()
                    .show(|ui, i| {
                        let line = &patch.lines[i];
                        if line.kind == '@' {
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
                        ui.row().fill().gap(9).bg(bg).mono().children(|ui| {
                            ui.row()
                                .w(104)
                                .h_fill()
                                .pr(8)
                                .bg(gutter)
                                .text_color(MUTED)
                                .text_size(12)
                                .children(|ui| {
                                    for n in [line.old, line.new] {
                                        ui.text(n.map(|v| v.to_string()).unwrap_or_default())
                                            .w(48)
                                            .text_align(Align::End);
                                    }
                                });
                            ui.text(line.kind).w(10).text_color(fg);
                            ui.text(&line.text).text_color(fg).selectable();
                        });
                    });
            });
        });
    });
}
pub fn show(ui: &mut Ui<'_>, s: &mut State, width: &mut f32, height: &mut f32) {
    ui.resizable(width)
        .min(255)
        .min_rest(360)
        .first(|ui| files(ui, s, height))
        .second(|ui| diff(ui, s));
}
