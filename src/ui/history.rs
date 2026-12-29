use super::*;
use cpui::{Rect, Style};
use smallgit::{git::Commit, graph::VISIBLE};

#[derive(Clone, Copy)]
pub(super) struct Columns {
    graph: f32,
    date: f32,
    author: f32,
    hash: f32,
}

impl Default for Columns {
    fn default() -> Self {
        Self {
            graph: 59.,
            date: 147.,
            author: 102.,
            hash: 91.,
        }
    }
}

fn title(ui: &mut Ui<'_>, label: impl std::fmt::Display) -> f32 {
    ui.row().fill().center().children(|ui| {
        ui.text(label);
    });
    ui.available_width()
}

impl Columns {
    // Keep the user's widths when a smaller window temporarily constrains a pane.
    // The subject takes the space left between the graph and the trailing columns.
    fn header(&mut self, ui: &mut Ui<'_>, s: &State, compact: bool) -> (Self, f32) {
        let palette = colors(ui);
        const MIN_SUBJECT: f32 = 200.;
        const MIN_DATE: f32 = 90.;
        const MIN_AUTHOR: f32 = 60.;
        let lanes = if s.filter.is_empty() {
            s.max_column.min(VISIBLE - 1)
        } else {
            0
        };
        let min_graph = (lanes * 16 + 32).max(44) as f32;
        let min_left = min_graph + SPLITTER + MIN_SUBJECT;
        let min_before_author = min_left + if compact { 0. } else { SPLITTER + MIN_DATE };
        let mut shown = *self;
        let mut subject_width = 0.;
        let mut description = |ui: &mut Ui<'_>| {
            ui.resizable(&mut self.graph)
                .min(min_graph)
                .min_rest(MIN_SUBJECT)
                .first(|ui| shown.graph = title(ui, "图谱"))
                .second(|ui| {
                    subject_width = title(ui, format_args!("提交说明   ({})", s.matches.len()));
                });
        };
        let with_date = |ui: &mut Ui<'_>| {
            if compact {
                description(ui);
            } else {
                ui.resizable(&mut self.date)
                    .size_second()
                    .min(MIN_DATE)
                    .min_rest(min_left)
                    .first(description)
                    .second(|ui| shown.date = title(ui, "日期"));
            }
        };
        ui.container(Style::row().overflow_hidden())
            .w_fill()
            .h(26)
            .text_color(palette.muted)
            .text_size(12)
            .children(|ui| {
                ui.resizable(&mut self.hash)
                    .size_second()
                    .min(72)
                    .min_rest(min_before_author + SPLITTER + MIN_AUTHOR)
                    .first(|ui| {
                        ui.resizable(&mut self.author)
                            .size_second()
                            .min(MIN_AUTHOR)
                            .min_rest(min_before_author)
                            .first(with_date)
                            .second(|ui| shown.author = title(ui, "作者"));
                    })
                    .second(|ui| shown.hash = title(ui, "提交"));
            });
        (shown, subject_width)
    }
}

fn ink(palette: &colors::Colors, i: usize) -> Color {
    [
        palette.blue,
        palette.teal,
        palette.violet,
        palette.shade(0xb75c16, 0xf3a061),
        palette.shade(0xb14878, 0xef91bd),
        palette.shade(0x157e93, 0x5cc9de),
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
    let palette = colors(ui);
    ui.canvas(width, 25).pointer_events_none().paint(|p| {
        let color = |c| if chosen { WHITE } else { ink(palette, c) };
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
        let fill = if chosen {
            palette.select
        } else {
            palette.background
        };
        p.rounded(Rect::new(pos - 5.5, 7., 11., 11.), 5.5, fill);
        if commit.is_none_or(|c| c.parents.len() > 1) {
            p.circle((pos, 12.5), 4., 2., color(point.1));
        } else {
            p.rounded(Rect::new(pos - 4., 8.5, 8., 8.), 4., color(point.1));
        }
    });
}
fn reference(ui: &mut Ui<'_>, r: &git::Reference, head: &git::Head, compact: bool) {
    let palette = colors(ui);
    let (icon, color) = match r.group {
        1 => (I::Tag, palette.violet),
        2 => (I::Cloud, palette.blue),
        3 => (I::Archive, palette.muted),
        _ => (I::GitBranch, palette.teal),
    };
    ui.row()
        .h(19)
        .px(5)
        .mr(6)
        .gap(4)
        .rounded(3)
        .bg(palette.background.mix(color, 0.11))
        .text_color(color)
        .font_normal()
        .children(|ui| {
            ui.icon(icon).size(13);
            let long = r.name.chars().count() > if compact { 10 } else { 20 };
            ui.text(&r.name)
                .text_size(12)
                .when(r.is_current_branch(head), |t| t.font_bold())
                .when(long, |t| t.w(if compact { 72 } else { 145 }).truncate());
        });
}
fn subject(ui: &mut Ui<'_>, repo: &Repo, c: &Commit, compact: bool) {
    ui.container(Style::row().fill().overflow_hidden())
        .children(|ui| {
            let max = if compact { 1 } else { 2 };
            for &i in c.labels.iter().take(max) {
                reference(ui, &repo.refs[i], repo.current(), compact);
            }
            if c.labels.len() > max {
                ui.text(format_args!("+{}  ", c.labels.len() - max))
                    .text_size(11);
            }
            ui.text(&c.subject).w_fill().truncate();
        });
}

pub(super) fn show(ui: &mut Ui<'_>, s: &mut State, columns: &mut Columns) {
    let palette = colors(ui);
    let compact = ui.available_width() < 980.;
    ui.row()
        .w_fill()
        .h(38)
        .px(10)
        .gap(10)
        .bg(palette.panel)
        .children(|ui| {
            ui.icon(I::GitBranch).size(16).text_color(palette.blue);
            if let Some(r) = s.repo.target() {
                let (close, chip) = ui
                    .row()
                    .w(136)
                    .pl(8)
                    .gap(4)
                    .bg(palette.background)
                    .border(1, palette.line)
                    .rounded(3)
                    .hover(|style| style.bg(palette.hover))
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
    let wip = usize::from(!filtered && s.repo.target().is_none() && s.repo.status.has_changes());
    let (columns, subject_width) = columns.header(ui, s, compact);
    let compact_labels = compact || subject_width < 440.;
    rule(ui);
    let count = s.matches.len() + wip;
    if count == 0 {
        let (_, empty) = ui.column().fill().center().children_with_response(|ui| {
            ui.text(if filtered {
                "没有匹配的记录"
            } else {
                "暂无提交记录"
            })
            .muted();
        });
        load_more(ui, s, &empty);
        return;
    }
    let mut selected = None;
    let list = ui.list(count).row_height(25).fill().show(|ui, n| {
        let row = n.checked_sub(wip).map(|i| s.matches[i]);
        let c = row.map(|i| &s.repo.log[i]);
        let active = s.commit == row;
        let head = s.repo.current();
        let current = c.is_some_and(|c| c.oid == head.oid);
        let fg = if active { WHITE } else { palette.muted };
        let (_, r) = ui
            .container(Style::row().overflow_hidden())
            .fill()
            .gap(SPLITTER)
            .bg(if active {
                palette.select
            } else {
                palette.background
            })
            .when(!active, |r| r.hover(|t| t.bg(palette.hover)))
            .when(current, |r| r.font_bold())
            .text_color(if active { WHITE } else { palette.ink })
            .children_with_response(|ui| {
                graph(ui, c, active, filtered, !head.oid.is_empty(), columns.graph);
                if let Some(c) = c {
                    subject(ui, &s.repo, c, compact_labels);
                    if !compact {
                        ui.text(&c.date)
                            .w(columns.date)
                            .text_color(fg)
                            .tabular_nums(true)
                            .truncate();
                    }
                    ui.text(&c.author)
                        .w(columns.author)
                        .text_color(fg)
                        .truncate();
                    ui.text(git::short(&c.oid))
                        .w(columns.hash)
                        .text_color(fg)
                        .mono()
                        .truncate();
                } else {
                    ui.text("未提交的更改").w_fill();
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
                    s.forms.open_branch(ui, Some(&c.oid), None);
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
        return;
    }
    load_more(ui, s, &list);
}

fn load_more(ui: &mut Ui<'_>, s: &mut State, list: &cpui::Response) {
    if !s.repo.more {
        return;
    }
    let at_end = ui.is_scrolled_to_end(list);
    let scrolled = ui.scroll_offset(list) > 0.;
    let down = list.hovered() && ui.input().scroll > 0.;
    ui.local_mut(
        "history-end",
        || false,
        |requested| {
            if !at_end {
                *requested = false;
                return;
            }
            if s.busy() || (!down && (*requested || !scrolled)) {
                return;
            }
            *requested = true;
            let mut scope = s.repo.scope.clone();
            scope.count += s.settings.page;
            s.scope(scope, Focus::Keep);
        },
    );
}
