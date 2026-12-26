use super::*;
use cpui::Rect;

fn graph(ui: &mut Ui<'_>, i: usize, active: bool, filtering: bool) {
    ui.canvas(72, 25).paint(|p| {
        // 两段合并用于验证跨行连线的对齐。筛选结果只有命中项，不虚构连线。
        let ink = if active { WHITE } else { BLUE };
        let side = if active {
            WHITE
        } else if i < 8 {
            TEAL
        } else {
            VIOLET
        };
        let branch = matches!(i, 3 | 4 | 6 | 10 | 11);
        let x = if branch { 38. } else { 18. };
        if !filtering {
            if i != 0 {
                p.line((18., 0.), (18., 13.), 1.8, ink);
            }
            if i + 1 < LOG.len() {
                p.line((18., 12.), (18., 25.), 1.8, ink);
            }
            match i {
                2 | 9 => {
                    p.line((18., 12.5), (38., 22.), 1.8, side);
                    p.line((38., 21.), (38., 25.), 1.8, side);
                }
                3..=6 | 10..=11 => p.line((38., 0.), (38., 25.), 1.8, side),
                7 | 12 => {
                    p.line((38., 0.), (38., 4.), 1.8, side);
                    p.line((38., 3.), (18., 12.5), 1.8, side);
                }
                _ => (),
            }
        }
        let color = if branch { side } else { ink };
        let fill = if active { SELECT } else { WHITE };
        p.rounded(Rect::new(x - 5.5, 7., 11., 11.), 5.5, fill);
        if matches!(i, 0 | 2 | 9) {
            p.circle((x, 12.5), 4., 2., color);
        } else {
            p.rounded(Rect::new(x - 4., 8.5, 8., 8.), 4., color);
        }
    });
}

fn reference(ui: &mut Ui<'_>, icon: I, label: &str, color: Color) {
    ui.row()
        .h(19)
        .px(5)
        .mr(6)
        .gap(4)
        .rounded(3)
        .bg(WHITE.mix(color, 0.11))
        .text_color(color)
        .children(|ui| {
            ui.icon(icon).size(13);
            ui.text(label).text_size(12).font_medium();
        });
}

pub fn show(ui: &mut Ui<'_>, state: &mut View) {
    ui.row()
        .w_fill()
        .h(38)
        .px(12)
        .gap(12)
        .bg(PANEL)
        .children(|ui| {
            ui.icon(I::GitBranch).size(16).text_color(BLUE);
            ui.text("所有分支").font_medium();
            ui.column().w(1).h(16).bg(LINE).children(|_| {});
            ui.checkbox(&mut state.refs, "显示远程分支");
            ui.spacer();
            ui.text_input(&mut state.query)
                .icon(I::Search)
                .small()
                .clearable()
                .placeholder("搜索提交、作者或哈希")
                .w(238);
        });
    rule(ui);
    ui.row()
        .w_fill()
        .h(26)
        .bg(WHITE)
        .text_color(MUTED)
        .text_size(12)
        .children(|ui| {
            ui.text("    图谱").w(72);
            ui.text("提交说明").w_fill();
            ui.text("日期").w(131);
            ui.text("作者").w(100);
            ui.text("提交").w(92);
        });
    rule(ui);
    let query = state.query.trim().to_lowercase();
    let rows: Vec<_> = (0..LOG.len())
        .filter(|&i| {
            let c = &LOG[i];
            query.is_empty()
                || c.id.contains(&query)
                || c.subject.to_lowercase().contains(&query)
                || c.author.contains(&query)
        })
        .collect();
    if rows.is_empty() {
        ui.column().fill().center().children(|ui| {
            ui.text("没有匹配的提交").muted();
        });
        return;
    }
    let list = ui
        .list(rows.len())
        .row_height(25)
        .fill()
        .row_key(|n| rows[n])
        .show(|ui, n| {
            let i = rows[n];
            let c = &LOG[i];
            let selected = state.row == i;
            let color = if selected { WHITE } else { MUTED };
            let (_, response) = ui
                .row()
                .fill()
                .bg(if selected { SELECT } else { WHITE })
                .when(!selected, |r| r.hover(|s| s.bg(HOVER)))
                .text_color(if selected { WHITE } else { INK })
                .children_with_response(|ui| {
                    graph(ui, i, selected, !query.is_empty());
                    match i {
                        1 => {
                            reference(ui, I::GitBranch, "master", BLUE);
                            if state.refs {
                                reference(ui, I::Cloud, "origin/master", BLUE);
                            }
                        }
                        3 => reference(ui, I::GitBranch, "feature/inventory", TEAL),
                        8 => reference(ui, I::Tag, "v0.8.0", VIOLET),
                        _ => (),
                    }
                    ui.text(c.subject).w_fill().truncate();
                    ui.text(c.time).w(131).text_color(color).tabular_nums(true);
                    ui.text(c.author).w(100).text_color(color);
                    ui.text(c.id).w(92).text_color(color).mono();
                });
            if response.clicked() {
                state.row = i;
            }
        });
    if state.jump {
        ui.scroll_to_row(&list, state.row);
        state.jump = false;
    }
}
