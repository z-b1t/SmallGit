use super::*;
use cpui::{Align, Date, Font, Rect, Style};
use regex::{Regex, RegexBuilder};
use smallgit::{git::Commit, graph::VISIBLE};
use std::collections::BTreeSet;
use std::time::Duration;

#[derive(Default)]
pub(super) struct Filter {
    pub selected_authors: BTreeSet<String>,
    authors: Vec<String>,
    author_query: String,
    dates: Option<(Date, Date)>,
}

impl Filter {
    fn is_empty(&self) -> bool {
        self.selected_authors.is_empty() && self.dates.is_none()
    }

    pub fn append(&mut self, log: &[Commit], start: usize, rows: &mut Vec<usize>) {
        if start == 0 {
            self.authors.clear();
        }
        for c in &log[start..] {
            if let Err(i) = self.authors.binary_search(&c.author) {
                self.authors.insert(i, c.author.clone());
            }
        }
        let dates = self
            .dates
            .map(|(from, to)| from.to_string()..=format!("{to} 23:59"));
        rows.extend((start..log.len()).filter(|&i| {
            let c = &log[i];
            dates.as_ref().is_none_or(|range| range.contains(&c.date))
                && (self.selected_authors.is_empty() || self.selected_authors.contains(&c.author))
        }));
    }

    fn date_picker(ui: &mut Ui<'_>, dates: &mut Option<(Date, Date)>, search: bool) -> bool {
        let range = dates.map(|(from, to)| format!("{from} – {to}"));
        let button = match search {
            true => ui
                .button(range.as_deref().unwrap_or("全部日期"))
                .icon(I::Calendar)
                .aria_label("搜索日期范围")
                .small()
                .outline()
                .response(),
            false => filter_title(ui, "日期", range.as_deref().unwrap_or_default()),
        };
        ui.popover(&button).align(Align::End).children(|ui| {
            let clear = ui.row().w_fill().children(|ui| {
                ui.text(range.as_deref().unwrap_or("选择起止日期"));
                ui.spacer();
                dates.is_some() && close_button(ui, "清除日期筛选")
            });
            let mut locale = ui.locale();
            let zh = cpui::Locale::zh_cn();
            locale.months = zh.months;
            locale.month_heading = zh.month_heading;
            locale.weekdays = zh.weekdays;
            locale.previous_month = zh.previous_month;
            locale.next_month = zh.next_month;
            ui.set_locale(locale);
            if clear {
                *dates = None;
            }
            if ui.calendar_range(dates).changed() || clear {
                ui.close_popover();
                return true;
            }
            false
        }) == Some(true)
    }

    fn author_picker(&mut self, ui: &mut Ui<'_>) -> bool {
        let selected = match self.selected_authors.first() {
            None => String::new(),
            Some(name) if self.selected_authors.len() == 1 => name.clone(),
            Some(_) => format!("已选 {} 位作者", self.selected_authors.len()),
        };
        let button = filter_title(ui, "作者", &selected);
        ui.popover(&button).align(Align::End).w(224).children(|ui| {
            if button.clicked() {
                self.author_query.clear();
            }
            let input = ui
                .text_input(&mut self.author_query)
                .placeholder("搜索作者")
                .aria_label("搜索作者")
                .icon(I::Search)
                .clearable()
                .w_fill()
                .response();
            if button.clicked() {
                ui.focus(&input);
            }
            if ui
                .menu_item("全部作者")
                .checked(self.selected_authors.is_empty())
                .clicked()
            {
                self.selected_authors.clear();
                return true;
            }
            let query = self.author_query.trim().to_lowercase();
            ui.scroll().w_fill().max_h(240).gap(7).px(7).children(|ui| {
                let mut changed = false;
                for name in &self.authors {
                    if !query.is_empty() && !name.to_lowercase().contains(&query) {
                        continue;
                    }
                    let mut checked = self.selected_authors.contains(name);
                    if !ui.checkbox(&mut checked, name).changed() {
                        continue;
                    }
                    changed = true;
                    if checked {
                        self.selected_authors.insert(name.clone());
                        continue;
                    }
                    self.selected_authors.remove(name);
                }
                changed
            })
        }) == Some(true)
    }
}

#[derive(Default)]
pub(super) struct Search {
    pub open: bool,
    pub focus: bool,
    pub previous: Option<String>,
    pub page: git::SearchPage,
    pub due: Option<Duration>,
    query: String,
    field: git::SearchField,
    dates: Option<(Date, Date)>,
    pattern: Option<Regex>,
}

impl Search {
    pub fn has_query(&self) -> bool {
        !self.query.trim().is_empty()
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.pattern = None;
        self.due = None;
        self.page = Default::default();
    }

    pub fn file_pattern(&self) -> Option<&Regex> {
        use git::SearchField::*;
        self.pattern
            .as_ref()
            .filter(|_| self.open && matches!(self.field, All | File))
    }

    fn filter(&self) -> git::Search {
        git::Search {
            field: self.field,
            pattern: self.pattern.clone(),
            dates: self
                .dates
                .map(|(from, to)| from.to_string()..=format!("{to} 23:59")),
        }
    }
}

fn search_bar(ui: &mut Ui<'_>, s: &mut State) {
    use git::SearchField::*;
    let search = &mut s.search;
    let field_changed = ui
        .select(
            &mut search.field,
            &[
                (All, "全部"),
                (Message, "提交信息"),
                (Author, "作者"),
                (File, "变更文件"),
            ],
        )
        .aria_label("搜索范围")
        .w(110)
        .small()
        .changed();
    let input = ui
        .text_input(&mut search.query)
        .icon(I::Search)
        .placeholder(match search.field {
            All => "搜索提交信息、ID、作者或文件路径",
            Message => "搜索提交标题、正文或 ID",
            Author => "搜索作者姓名或邮箱",
            File => "搜索变更文件名或路径",
        })
        .aria_label("搜索所有提交")
        .small()
        .clearable()
        .w_fill()
        .response();
    if std::mem::take(&mut search.focus) {
        ui.focus(&input);
        ui.select_text(&input, 0..search.query.len());
    }
    let dates_changed = Filter::date_picker(ui, &mut search.dates, true);
    let start = ui
        .button("搜索")
        .small()
        .primary()
        .disabled(!search.has_query())
        .clicked()
        || ui.key_pressed_on(&input, Key::Enter)
        || dates_changed
        || field_changed;
    let now = ui.elapsed();
    if start || input.changed() {
        let due = match start {
            true => now,
            false => now + Duration::from_millis(300),
        };
        s.reset_search(due);
    }
    let Some(due) = s.search.due else { return };
    if now < due {
        ui.request_repaint_after(due - now);
        return;
    }
    if s.busy() {
        return;
    }
    s.search.due = None;
    let Ok(pattern) = RegexBuilder::new(&regex::escape(s.search.query.trim()))
        .case_insensitive(true)
        .build()
    else {
        ui.toast("搜索词过长，请缩短后重试。");
        return;
    };
    s.search.pattern = Some(pattern);
    s.request(Job::Search(s.search.filter(), 0));
}

fn close_button(ui: &mut Ui<'_>, label: &str) -> bool {
    ui.button(label)
        .icon(I::Close)
        .icon_only()
        .small()
        .ghost()
        .tooltip(label)
        .clicked()
}

#[derive(Default)]
pub(super) struct Find {
    pub open: bool,
    pub focus: bool,
    query: String,
    case_sensitive: bool,
    whole_word: bool,
    regex: bool,
    pattern: Option<Regex>,
    pub hits: Vec<usize>,
}

impl Find {
    pub fn close(&mut self) {
        self.open = false;
        self.pattern = None;
        self.hits.clear();
    }

    fn compile(&self) -> Option<Regex> {
        if self.query.is_empty() {
            return None;
        }
        let text = match self.regex {
            true => self.query.clone(),
            false => regex::escape(&self.query),
        };
        let pattern = match self.whole_word {
            true => format!(r"\b{{start-half}}(?:{text})\b{{end-half}}"),
            false => text,
        };
        RegexBuilder::new(&pattern)
            .case_insensitive(!self.case_sensitive)
            .build()
            .ok()
    }

    pub fn append(&mut self, log: &[Commit], rows: &[usize]) {
        if let Some(pattern) = &self.pattern {
            self.hits
                .extend(rows.iter().copied().filter(|&i| log[i].matches(pattern)));
        }
    }

    fn navigate(&self, selected: Option<usize>, previous: bool) -> usize {
        let n = self.hits.len();
        if previous {
            let pos = self.hits.partition_point(|&i| Some(i) < selected);
            return self.hits[(pos + n - 1) % n];
        }
        self.hits[self.hits.partition_point(|&i| Some(i) <= selected) % n]
    }
}

fn find_bar(ui: &mut Ui<'_>, s: &mut State) {
    let find = &mut s.find;
    let opening = !find.open;
    find.open = true;
    let input = ui
        .text_input(&mut find.query)
        .icon(I::Search)
        .placeholder("查找作者、提交说明或提交 ID")
        .aria_label("查找提交")
        .small()
        .clearable()
        .w_fill()
        .response();
    if std::mem::take(&mut find.focus) {
        ui.focus(&input);
        ui.select_text(&input, 0..find.query.len());
    }
    let mut options = ui
        .toggle(&mut find.case_sensitive, "Aa")
        .aria_label("区分大小写")
        .small()
        .tooltip("区分大小写")
        .changed();
    for (value, icon, label) in [
        (&mut find.whole_word, I::WholeWord, "全字匹配"),
        (&mut find.regex, I::Regex, "使用正则表达式"),
    ] {
        options |= ui
            .toggle(value, label)
            .icon(icon)
            .icon_only()
            .small()
            .tooltip(label)
            .changed();
    }
    let changed = opening || input.changed() || options;
    if changed {
        find.pattern = find.compile();
        find.hits.clear();
        find.append(&s.repo.log, &s.history_rows);
    }
    let count = find.hits.len();
    let palette = colors(ui);
    ui.row().w(82).center().text_size(12).children(|ui| {
        if find.query.is_empty() {
            ui.text("已加载记录").muted();
            return;
        }
        if count == 0 {
            let message = match find.pattern {
                Some(_) => "无结果",
                None => "正则无效",
            };
            ui.text(message).text_color(palette.red);
            return;
        }
        let current = s.commit.and_then(|i| find.hits.binary_search(&i).ok());
        ui.text(format_args!("{} / {count}", current.map_or(0, |i| i + 1)));
    });
    let mut arrow = |label, icon, tip| {
        ui.button(label)
            .small()
            .ghost()
            .icon(icon)
            .icon_only()
            .tooltip(tip)
            .disabled(count == 0)
            .clicked()
    };
    let previous = arrow("上一个", I::ArrowUp, "上一个 (Shift+Enter)");
    let next = arrow("下一个", I::ArrowDown, "下一个 (Enter)");
    if close_button(ui, "关闭查找 (Esc)") {
        find.close();
        return;
    }
    let enter = ui.key_pressed_on(&input, Key::Enter);
    if options || previous || next || enter {
        ui.focus(&input);
    }
    if count == 0 || !(changed || previous || next || enter) {
        return;
    }
    let target = match changed {
        true => find.hits[0],
        false => find.navigate(s.commit, previous || (enter && ui.input().shift)),
    };
    if s.commit != Some(target) {
        s.select(Some(target));
    }
    s.jump = true;
}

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

fn filter_title(ui: &mut Ui<'_>, label: &str, value: &str) -> cpui::Response {
    ui.row().fill().center().children(|ui| {
        ui.text(label);
        ui.row().absolute().right(1).inset_y(0).children(|ui| {
            ui.button(format_args!("筛选{label}"))
                .icon(I::Filter)
                .icon_only()
                .small()
                .ghost()
                .when(!value.is_empty(), |b| b.primary())
                .tooltip(format_args!("筛选{label}  {value}"))
                .response()
        })
    })
}

impl Columns {
    // Keep the user's widths when a smaller window temporarily constrains a pane.
    // The subject takes the space left between the graph and the trailing columns.
    fn header(&mut self, ui: &mut Ui<'_>, s: &mut State) -> (Self, f32, bool) {
        let palette = colors(ui);
        const MIN_SUBJECT: f32 = 200.;
        const MIN_DATE: f32 = 90.;
        const MIN_AUTHOR: f32 = 76.;
        let lanes = if s.filter.is_empty() {
            s.max_column.min(VISIBLE - 1)
        } else {
            0
        };
        let min_graph = (lanes * 16 + 32).max(44) as f32;
        let min_left = match s.search.open {
            true => MIN_SUBJECT,
            false => min_graph + SPLITTER + MIN_SUBJECT,
        };
        let min_before_author = min_left + SPLITTER + MIN_DATE;
        let mut shown = *self;
        let mut subject_width = 0.;
        let mut changed = false;
        let description = |ui: &mut Ui<'_>| {
            if s.search.open {
                let count = s.search.page.log.len();
                let more = match s.search.page.next {
                    Some(_) => "+",
                    None => "",
                };
                subject_width = title(ui, format_args!("提交说明   ({count}{more})"));
                return;
            }
            ui.resizable(&mut self.graph)
                .min(min_graph)
                .min_rest(MIN_SUBJECT)
                .first(|ui| shown.graph = title(ui, "图谱"))
                .second(|ui| {
                    subject_width =
                        title(ui, format_args!("提交说明   ({})", s.history_rows.len()));
                });
        };
        let with_author = |ui: &mut Ui<'_>| {
            ui.resizable(&mut self.author)
                .size_second()
                .min(MIN_AUTHOR)
                .min_rest(min_before_author)
                .first(|ui| {
                    ui.resizable(&mut self.date)
                        .size_second()
                        .min(MIN_DATE)
                        .min_rest(min_left)
                        .first(description)
                        .second(|ui| {
                            shown.date = ui.available_width();
                            if s.search.open {
                                title(ui, "日期");
                                return;
                            }
                            changed = Filter::date_picker(ui, &mut s.filter.dates, false);
                        });
                })
                .second(|ui| {
                    shown.author = ui.available_width();
                    if s.search.open {
                        title(ui, "作者");
                        return;
                    }
                    changed |= s.filter.author_picker(ui);
                });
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
                    .first(with_author)
                    .second(|ui| shown.hash = title(ui, "提交"));
            });
        (shown, subject_width, changed)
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
fn marked<'u, 'a>(
    ui: &'u mut Ui<'a>,
    text: &str,
    pattern: &Regex,
    width: f32,
    hash: bool,
) -> cpui::Element<'u, 'a, cpui::RichText<()>> {
    let bg = colors(ui).shade(0xffda71, 0xffc65a);
    let value = match hash {
        true if pattern.is_match(git::short(text)) || !pattern.is_match(text) => git::short(text),
        _ => text,
    };
    let mut matches = pattern
        .find_iter(value)
        .filter(|m| !m.is_empty())
        .peekable();
    let font = Font::ui(ui.theme().font_size).bold();
    let start = match matches.peek() {
        Some(m) if hash => m.start().min(value.len() - git::short(value).len()),
        Some(m) if ui.font_system().measure(font, &value[..m.end()]) > width - 14. => m.start(),
        _ => 0,
    };
    ui.rich_text::<()>(|t| {
        if start > 0 {
            t.text("…");
        }
        let mut part = |s: &str, highlight: bool| {
            let run = match hash {
                true => t.text(s).mono(),
                false => t.text(s),
            };
            if highlight {
                run.bg(bg).text_color(Color::hex(0x392800));
            }
        };
        let mut pos = start;
        for m in matches {
            if pos < m.start() {
                part(&value[pos..m.start()], false);
            }
            part(m.as_str(), true);
            pos = m.end();
        }
        part(&value[pos..], false);
    })
    .truncate()
    .when(start > 0 || hash, |t| t.tooltip(text))
}

fn subject(ui: &mut Ui<'_>, repo: &Repo, c: &Commit, compact: bool, pattern: Option<&Regex>) {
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
            if let Some(pattern) = pattern {
                ui.row().fill().children(|ui| {
                    let width = ui.available_width();
                    marked(ui, &c.subject, pattern, width, false).w_fill();
                });
                return;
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
            if s.search.open {
                search_bar(ui, s);
                return;
            }
            ui.icon(I::GitBranch).size(16).text_color(palette.blue);
            let mut choices = Vec::with_capacity(s.groups[0].len() + 3);
            choices.extend([(None, "所有分支"), (Some(Scope::CURRENT), "当前分支")]);
            let mut has_current = false;
            for &i in &s.groups[0] {
                let r = &s.repo.refs[i];
                has_current |= r.is_current_branch(s.repo.current());
                choices.push((Some(r.key.as_str()), r.name.as_str()));
            }
            let target = s.repo.target();
            if let Some(r) = target.filter(|r| r.group != 0) {
                choices.push((Some(r.key.as_str()), r.name.as_str()));
            }
            let mut selected = s.repo.scope.reference.as_deref();
            ui.select(&mut selected, &choices)
                .aria_label("查看分支")
                .small()
                .w(180)
                .when(!has_current, |b| {
                    b.disabled_options(&[Some(Scope::CURRENT)])
                })
                .when_some(target, |b, r| b.tooltip(&r.name));
            if target.is_some()
                && ui
                    .button("清除历史筛选")
                    .icon(I::Close)
                    .icon_only()
                    .tooltip("显示所有分支")
                    .small()
                    .ghost()
                    .clicked()
            {
                selected = None;
            }
            if selected != s.repo.scope.reference.as_deref() {
                s.scope_ref(selected.map(str::to_owned));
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
            if s.find.open || s.find.focus {
                if !compact {
                    ui.row().w(528).gap(3).children(|ui| find_bar(ui, s));
                }
                return;
            }
            if ui
                .button("查找")
                .icon(I::Search)
                .when(compact, |b| b.icon_only())
                .ghost()
                .small()
                .tooltip("查找提交 (Ctrl+F)")
                .clicked()
            {
                s.find.focus = true;
            }
        });
    if !s.search.open && compact && (s.find.open || s.find.focus) {
        ui.row()
            .w_fill()
            .px(10)
            .gap(3)
            .h(34)
            .bg(palette.panel)
            .children(|ui| find_bar(ui, s));
    }
    rule(ui);
    if s.search.open && !s.search.has_query() {
        return;
    }
    let (columns, subject_width, changed) = columns.header(ui, s);
    if changed {
        s.reindex();
        s.jump = true;
        let first = s
            .find
            .hits
            .first()
            .or_else(|| s.history_rows.first())
            .copied();
        if first != s.commit && (!s.filter.is_empty() || !s.find.hits.is_empty()) {
            s.select(first);
        }
    }
    let filtered = s.search.open || !s.filter.is_empty();
    let wip = usize::from(!filtered && s.repo.target().is_none() && s.repo.status.has_changes());
    let compact_labels = compact || subject_width < 440.;
    rule(ui);
    let count = match s.search.open {
        true => s.search.page.log.len(),
        false => s.history_rows.len() + wip,
    };
    if count == 0 {
        let (_, empty) = ui.column().fill().center().children_with_response(|ui| {
            if s.search.open && (s.search.due.is_some() || s.busy()) {
                ui.spinner().size(18);
                ui.text("正在搜索所有提交…").muted();
                return;
            }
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
        let (row, log) = match s.search.open {
            true => (Some(n), &s.search.page.log),
            false => (n.checked_sub(wip).map(|i| s.history_rows[i]), &s.repo.log),
        };
        let c = row.map(|i| &log[i]);
        let active = s.commit == row;
        let head = s.repo.current();
        let current = c.is_some_and(|c| c.oid == head.oid);
        let fg = if active { WHITE } else { palette.muted };
        let (_, r) = ui
            .container(Style::row().overflow_hidden())
            .fill()
            .when(s.search.open, |r| r.pl(10))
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
                if !s.search.open {
                    graph(ui, c, active, filtered, !head.oid.is_empty(), columns.graph);
                }
                if let Some(c) = c {
                    use git::SearchField::*;
                    let pattern = s.search.pattern.as_ref();
                    let (message, author) = match (s.search.open, s.search.field) {
                        (true, File) => (None, None),
                        (true, Message) => (pattern, None),
                        (true, Author) => (None, pattern),
                        (true, All) => (pattern, pattern),
                        (false, _) => {
                            let hit = row
                                .filter(|i| s.find.hits.binary_search(i).is_ok())
                                .and(s.find.pattern.as_ref());
                            (hit, hit)
                        }
                    };
                    subject(ui, &s.repo, c, compact_labels, message);
                    ui.text(&c.date)
                        .w(columns.date)
                        .text_color(fg)
                        .tabular_nums(true)
                        .truncate();
                    match author {
                        Some(p) => {
                            marked(ui, &c.author, p, columns.author, false)
                                .w(columns.author)
                                .text_color(fg);
                        }
                        None => {
                            ui.text(&c.author)
                                .w(columns.author)
                                .text_color(fg)
                                .truncate();
                        }
                    }
                    if let Some(pattern) = message {
                        marked(ui, &c.oid, pattern, columns.hash, true)
                            .w(columns.hash)
                            .text_color(fg);
                        return;
                    }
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
                if ui
                    .menu_item("从此提交创建工作树…")
                    .icon(I::ListTree)
                    .disabled(s.repo.worktree_error.is_some())
                    .clicked()
                {
                    s.forms.open_worktree(ui, &s.repo, None, Some(&c.oid));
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
        let row = match s.search.open {
            true => s.commit.unwrap_or(0),
            false => s
                .commit
                .and_then(|i| s.history_rows.binary_search(&i).ok())
                .map_or(0, |n| n + wip),
        };
        ui.scroll_to_row(&list, row);
        s.jump = false;
        return;
    }
    load_more(ui, s, &list);
}

fn load_more(ui: &mut Ui<'_>, s: &mut State, list: &cpui::Response) {
    let more = match s.search.open {
        true => s.search.page.next.is_some(),
        false => s.repo.more,
    };
    if !more {
        return;
    }
    let at_end = ui.is_scrolled_to_end(list);
    let scrolled = ui.scroll_offset(list) > 0.;
    let down = list.hovered() && ui.input().scroll > 0.;
    ui.local_mut(
        ("history-end", s.search.open),
        || false,
        |requested| {
            if !at_end {
                *requested = false;
                return;
            }
            if s.busy() || s.conflict_dirty() || (!down && (*requested || !scrolled)) {
                return;
            }
            *requested = true;
            if let Some(skip) = s.search.page.next {
                s.request(Job::Search(s.search.filter(), skip));
                return;
            }
            let mut scope = s.repo.scope.clone();
            scope.count += s.settings.page;
            s.scope(scope, Focus::Keep);
        },
    );
}
