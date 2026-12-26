use super::*;
use cpui::Align;

fn section(ui: &mut Ui<'_>, state: &mut View, staged: bool) {
    let count = state.staged.iter().filter(|&&s| s == staged).count();
    let (title, action) = if staged {
        ("已暂存文件", "全部取消暂存")
    } else {
        ("未暂存文件", "全部暂存")
    };
    ui.row()
        .w_fill()
        .h(30)
        .px(12)
        .gap(6)
        .bg(PANEL)
        .children(|ui| {
            ui.text(format_args!("{title}  ({count})")).font_semibold();
            ui.spacer();
            if count > 0 {
                let (_, r) = ui
                    .row()
                    .px(4)
                    .py(2)
                    .rounded(3)
                    .hover(|s| s.bg(HOVER))
                    .children_with_response(|ui| {
                        ui.text(action).text_color(BLUE).text_size(12);
                    });
                if r.clicked() {
                    state.staged.fill(!staged);
                }
            }
        });
    rule(ui);
    ui.scroll().fill().children(|ui| {
        for (idx, &(path, _)) in FILES.iter().enumerate() {
            if state.staged[idx] != staged {
                continue;
            }
            let selected = state.file == idx;
            ui.key(idx, |ui| {
                ui.row()
                    .h(26)
                    .w_fill()
                    .pl(12)
                    .pr(6)
                    .gap(5)
                    .bg(if selected {
                        Color::hex(0xe0edff)
                    } else {
                        WHITE
                    })
                    .when(!selected, |r| r.hover(|s| s.bg(HOVER)))
                    .children(|ui| {
                        let (_, row) = ui.row().fill().gap(9).children_with_response(|ui| {
                            let (letter, color) = match idx {
                                1 => ("A", TEAL),
                                6 if !staged => ("?", VIOLET),
                                6 => ("A", TEAL),
                                _ => ("M", Color::hex(0xb66b00)),
                            };
                            ui.row()
                                .size(16, 16)
                                .center()
                                .rounded(3)
                                .bg(WHITE.mix(color, 0.13))
                                .children(|ui| {
                                    ui.text(letter).text_size(11).text_color(color).font_bold();
                                });
                            ui.text(path).w_fill().truncate().text_color(if selected {
                                BLUE
                            } else {
                                INK
                            });
                        });
                        if row.clicked() {
                            state.file = idx;
                        }
                        let (_, button) = ui
                            .row()
                            .size(22, 22)
                            .center()
                            .rounded(3)
                            .hover(|s| s.bg(WHITE))
                            .children_with_response(|ui| {
                                ui.icon(if staged { I::Minus } else { I::Plus })
                                    .size(15)
                                    .text_color(BLUE);
                            });
                        if button.clicked() {
                            state.staged[idx] = !staged;
                            state.file = idx;
                        }
                    });
            });
        }
        if count == 0 {
            ui.row().px(12).py(10).children(|ui| {
                ui.text("没有文件").muted();
            });
        }
    });
}

fn files(ui: &mut Ui<'_>, state: &mut View, height: &mut f32) {
    if state.row == 0 {
        ui.resizable(height)
            .vertical()
            .min(70)
            .min_rest(90)
            .first(|ui| section(ui, state, true))
            .second(|ui| section(ui, state, false));
    } else {
        let c = &LOG[state.row];
        ui.row()
            .w_fill()
            .h(30)
            .px(12)
            .gap(8)
            .bg(PANEL)
            .children(|ui| {
                ui.icon(I::Commit).size(16).text_color(BLUE);
                ui.text(c.id).mono().text_color(BLUE);
                ui.text(c.author);
                ui.spacer();
                ui.text(c.time).muted();
            });
        rule(ui);
        ui.column().w_fill().p(12).gap(6).children(|ui| {
            ui.text(c.subject).font_semibold();
            ui.text("更改的文件  (1)").muted();
        });
        ui.row()
            .w_fill()
            .h(26)
            .px(12)
            .gap(8)
            .bg(HOVER)
            .children(|ui| {
                ui.icon(I::FileCode).size(15).text_color(BLUE);
                ui.text(c.path).w_fill().truncate();
            });
    }
}

fn diff(ui: &mut Ui<'_>, state: &View) {
    let (path, patch) = if state.row == 0 {
        FILES[state.file]
    } else {
        (LOG[state.row].path, LOG[state.row].diff)
    };
    let adds = patch.lines().filter(|s| s.starts_with('+')).count();
    let dels = patch.lines().filter(|s| s.starts_with('-')).count();
    let total = patch.lines().count();
    let start = if state.row == 0 && state.file == 3 {
        58
    } else {
        1
    };
    ui.row()
        .w_fill()
        .h(30)
        .px(12)
        .gap(8)
        .bg(PANEL)
        .children(|ui| {
            ui.icon(I::FileCode).size(16).text_color(BLUE);
            ui.text(path).w_fill().truncate().font_medium();
            ui.text(format_args!("+{adds}"))
                .text_color(TEAL)
                .mono()
                .font_semibold();
            ui.text(format_args!("−{dels}"))
                .text_color(RED)
                .mono()
                .font_semibold();
        });
    rule(ui);
    ui.scroll().fill().both_axes().children(|ui| {
        ui.row()
            .h(25)
            .w_fill()
            .px(13)
            .bg(Color::hex(0xeff6ff))
            .children(|ui| {
                ui.text(format_args!(
                    "@@ -{start},{} +{start},{} @@",
                    total - adds,
                    total - dels
                ))
                .text_color(BLUE)
                .mono()
                .text_size(12);
            });
        let (mut old, mut new) = (start, start);
        for line in patch.lines() {
            let sign = &line[..1];
            let (back, fg, gutter) = match sign {
                "+" => (
                    Color::hex(0xe2f8e9),
                    Color::hex(0x116338),
                    Color::hex(0xcaf0d7),
                ),
                "-" => (
                    Color::hex(0xffe8e8),
                    Color::hex(0x9b2430),
                    Color::hex(0xffd7d9),
                ),
                _ => (WHITE, INK, Color::hex(0xf7f9fb)),
            };
            ui.row()
                .w_fill()
                .h(21)
                .gap(10)
                .bg(back)
                .mono()
                .children(|ui| {
                    ui.row()
                        .w(88)
                        .h_fill()
                        .pr(8)
                        .bg(gutter)
                        .text_color(MUTED)
                        .text_size(12)
                        .children(|ui| {
                            ui.text(if sign == "+" {
                                String::new()
                            } else {
                                old.to_string()
                            })
                            .w(40)
                            .text_align(Align::End);
                            ui.text(if sign == "-" {
                                String::new()
                            } else {
                                new.to_string()
                            })
                            .w(40)
                            .text_align(Align::End);
                        });
                    ui.text(sign).w(10).text_color(fg);
                    ui.text(&line[1..]).text_color(fg);
                });
            if sign != "+" {
                old += 1;
            }
            if sign != "-" {
                new += 1;
            }
        }
    });
}

pub fn show(ui: &mut Ui<'_>, state: &mut View, width: &mut f32, height: &mut f32) {
    ui.resizable(width)
        .min(255)
        .min_rest(350)
        .first(|ui| files(ui, state, height))
        .second(|ui| diff(ui, state));
}
