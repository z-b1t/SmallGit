use super::*;
use cpui::Rect;
use gittools::{git::Commit, graph::VISIBLE};

fn ink(i: usize) -> Color {
    [
        BLUE,
        TEAL,
        VIOLET,
        Color::hex(0xb75c16),
        Color::hex(0xb14878),
        Color::hex(0x157e93),
    ][i % 6]
}
fn graph(
    ui: &mut Ui<'_>,
    commit: Option<&Commit>,
    chosen: bool,
    filter: bool,
    head: bool,
    width: f32,
) {
    ui.canvas(width, 25).paint(|p| {
        let color = |c| if chosen { WHITE } else { ink(c) };
        let x = |i: usize| 18. + i.min(VISIBLE - 1) as f32 * 16.;
        let point = if let Some(c) = commit {
            let g = &c.graph;
            if !filter {
                for (i, &shade) in g.incoming.iter().enumerate() {
                    p.line((x(i), 0.), (x(i), 13.), 1.8, color(shade));
                }
                for &(from, to, shade) in &g.edges {
                    if from >= VISIBLE && to >= VISIBLE {
                        continue;
                    }
                    p.line((x(from), 12.), (x(to), 25.), 1.8, color(shade));
                }
            }
            (if filter { 0 } else { g.column }, g.color)
        } else {
            if head && !filter {
                p.line((x(0), 12.), (x(0), 25.), 1.8, color(0));
            }
            (0, 0)
        };
        let pos = x(point.0);
        if point.0 >= VISIBLE {
            p.icon(I::More, Rect::new(pos - 7., 5., 14., 14.), color(point.1));
            return;
        }
        let fill = if chosen { SELECT } else { WHITE };
        p.rounded(Rect::new(pos - 5.5, 7., 11., 11.), 5.5, fill);
        if commit.is_none_or(|c| c.parents.len() > 1) {
            p.circle((pos, 12.5), 4., 2., color(point.1));
        } else {
            p.rounded(Rect::new(pos - 4., 8.5, 8., 8.), 4., color(point.1));
        }
    });
}
fn reference(ui: &mut Ui<'_>, r: &git::Reference, head: &git::Head, compact: bool) {
    let (icon, color) = match r.group {
        1 => (I::Tag, VIOLET),
        2 => (I::Cloud, BLUE),
        3 => (I::Archive, MUTED),
        _ => (I::GitBranch, TEAL),
    };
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
            let long = r.name.chars().count() > if compact { 10 } else { 20 };
            ui.text(&r.name)
                .text_size(12)
                .when(r.is_current_branch(head), |t| t.font_bold())
                .when(long, |t| t.w(if compact { 72 } else { 145 }).truncate());
        });
}
pub fn show(ui: &mut Ui<'_>, s: &mut State) {
    let compact = ui.available_width() < 980.;
    ui.row()
        .w_fill()
        .h(38)
        .px(10)
        .gap(10)
        .bg(PANEL)
        .children(|ui| {
            ui.icon(I::GitBranch).size(16).text_color(BLUE);
            if let Some(r) = s.repo.target() {
                let (close, chip) = ui
                    .row()
                    .w(136)
                    .pl(8)
                    .gap(4)
                    .bg(WHITE)
                    .border(1, LINE)
                    .rounded(3)
                    .hover(|style| style.bg(HOVER))
                    .children_with_response(|ui| {
                        ui.text(&r.name)
                            .text_size(12)
                            .when(r.is_current_branch(s.repo.current()), |t| t.font_bold())
                            .w_fill()
                            .truncate();
                        ui.button("清除历史筛选")
                            .icon(I::Close)
                            .icon_only()
                            .tooltip("显示所有分支")
                            .small()
                            .ghost()
                            .clicked()
                    });
                if close || chip.clicked() {
                    s.scope_ref(None);
                }
            } else {
                ui.text("所有分支").font_medium();
            }
            divider(ui);
            let mut remote = s.repo.scope.remote;
            if ui.checkbox(&mut remote, "显示远程分支").changed() {
                let mut scope = s.repo.scope.clone();
                scope.remote = remote;
                if !remote && s.repo.target().is_some_and(|r| r.group == 2) {
                    scope.reference = None;
                }
                s.scope(scope, Focus::Keep);
            }
            ui.spacer();
            if s.repo.more && ui.button("加载更多").small().outline().clicked() {
                let mut scope = s.repo.scope.clone();
                scope.count += s.settings.page;
                s.scope(scope, Focus::Keep);
            }
            if ui
                .text_input(&mut s.query)
                .icon(I::Search)
                .small()
                .clearable()
                .placeholder("在已加载记录中搜索")
                .w(if compact { 174 } else { 235 })
                .changed()
            {
                s.reindex();
                s.jump = true;
                if !s.filter.is_empty()
                    && let Some(first) = s.matches.first().copied()
                {
                    s.select(Some(first));
                }
            }
        });
    rule(ui);
    let filtered = !s.filter.is_empty();
    let wip = usize::from(!filtered && s.repo.target().is_none());
    let width = (s.max_column.min(VISIBLE - 1) * 16 + 37).max(64) as f32;
    let width = if filtered { 64. } else { width };
    ui.row()
        .w_fill()
        .h(26)
        .text_color(MUTED)
        .text_size(12)
        .children(|ui| {
            ui.text("    图谱").w(width);
            ui.text(format_args!("提交说明   ({})", s.matches.len()))
                .w_fill();
            if !compact {
                ui.text("日期").w(152);
            }
            ui.text("作者").w(107);
            ui.text("提交").w(91);
        });
    rule(ui);
    let count = s.matches.len() + wip;
    if count == 0 {
        center(ui, "没有匹配的记录");
        return;
    }
    let mut selected = None;
    let list = ui.list(count).row_height(25).fill().show(|ui, n| {
        let row = n.checked_sub(wip).map(|i| s.matches[i]);
        let c = row.map(|i| &s.repo.log[i]);
        let active = s.commit == row;
        let fg = if active { WHITE } else { MUTED };
        let (_, r) = ui
            .row()
            .fill()
            .bg(if active { SELECT } else { WHITE })
            .when(!active, |r| r.hover(|t| t.bg(HOVER)))
            .text_color(if active { WHITE } else { INK })
            .children_with_response(|ui| {
                graph(
                    ui,
                    c,
                    active,
                    filtered,
                    !s.repo.current().oid.is_empty(),
                    width,
                );
                if let Some(c) = c {
                    let max = if compact { 1 } else { 2 };
                    for &i in c.labels.iter().take(max) {
                        reference(ui, &s.repo.refs[i], s.repo.current(), compact);
                    }
                    if c.labels.len() > max {
                        ui.text(format_args!("+{}  ", c.labels.len() - max))
                            .text_size(11);
                    }
                    ui.text(&c.subject).w_fill().truncate();
                    if !compact {
                        ui.text(&c.date).w(152).text_color(fg).tabular_nums(true);
                    }
                    ui.text(&c.author).w(107).text_color(fg).truncate();
                    ui.text(git::short(&c.oid)).w(91).text_color(fg).mono();
                } else {
                    let clean = s.repo.status.work.is_empty() && s.repo.status.staged.is_empty();
                    ui.text(if clean {
                        "工作区干净"
                    } else {
                        "未提交的更改"
                    })
                    .w_fill();
                }
            });
        if r.clicked() {
            selected = Some(row);
        }
        if let Some(c) = c {
            ui.context_menu(&r).children(|ui| {
                if ui.menu_item("查看提交详情").icon(I::History).clicked() {
                    selected = Some(row);
                }
                if ui
                    .menu_item("从此提交创建分支…")
                    .icon(I::GitBranch)
                    .clicked()
                {
                    s.forms.branch_base = Some(c.oid.clone());
                    s.create = true;
                    s.branch.clear();
                    ui.open_dialog("branch");
                }
                ui.menu_separator();
                if ui.menu_item("复制完整提交 ID").icon(I::Copy).clicked() {
                    ui.copy_text(&c.oid);
                }
                if ui.menu_item("复制提交说明").clicked() {
                    ui.copy_text(&c.subject);
                }
            });
        }
    });
    if let Some(commit) = selected {
        s.select(commit);
    }
    if s.jump {
        let row = s
            .commit
            .and_then(|i| s.matches.iter().position(|&r| r == i))
            .map_or(0, |n| n + wip);
        ui.scroll_to_row(&list, row);
        s.jump = false;
    }
}
