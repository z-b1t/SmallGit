use super::*;
use std::collections::BTreeSet;

const FILTER_HEIGHT: f32 = 28.;
const MIN_STAGING_HEIGHT: f32 = 188.;

#[derive(Default)]
pub struct Editor {
    pub options: git::CommitOptions,
    pub push: bool,
    pub pull_request: bool,
    pub focus: bool,
    prefilled: bool,
    pub search: String,
    pub by_path: bool,
    pub short_paths: bool,
    pub diff_mode: changes::DiffMode,
    pub hide_numbers: bool,
    pub hide_spaces: bool,
    pub discard: Option<git::Hunk>,
    pub marked: BTreeSet<usize>,
    pub anchor: usize,
    file_ratio: Option<f32>,
    staged_ratio: Option<f32>,
    height: Option<f32>,
}
impl Editor {
    pub fn file_filter(&self) -> impl Fn(&File) -> bool + use<> {
        let query = self.search.trim().to_lowercase();
        move |file| query.is_empty() || file.search_label().contains(&query)
    }

    pub fn reset_options(&mut self) {
        self.prefilled = false;
        self.options = git::CommitOptions::default();
        self.push = false;
        self.pull_request = false;
    }
}

pub fn open_comparison(ui: &mut Ui<'_>, url: &str) {
    #[cfg(windows)]
    let cmd = "explorer.exe";
    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(not(any(windows, target_os = "macos")))]
    let cmd = "xdg-open";
    if std::process::Command::new(cmd).arg(url).spawn().is_err() {
        ui.copy_text(url);
        ui.toast("未能打开浏览器，已复制拉取请求链接");
    }
}

// The history pane has the same staging controls, without the commit editor below it.
pub fn workspace(ui: &mut Ui<'_>, s: &mut State, history_height: Option<f32>) {
    let palette = colors(ui);
    let mut height = s.editor.height.unwrap_or(157.);
    let available = chrome::workspace_height(ui, s) - SPLITTER;
    let filters_height = FILTER_HEIGHT + 1.;
    // CPUI clamps a split to fit a small window without changing its stored size.
    let area = match history_height {
        Some(lower) => lower.min(available - HISTORY_MIN_HEIGHT) - filters_height,
        None => (available - filters_height - height).max(MIN_STAGING_HEIGHT),
    };
    let width = (ui.available_width() - SPLITTER).max(1.);
    let rows = (area - SPLITTER).max(1.);
    let mut files = width * s.editor.file_ratio.unwrap_or(0.5);
    let mut staged = rows * s.editor.staged_ratio.unwrap_or(0.5);
    let mut t = ui.theme();
    t.radius = 1.;
    t.control_height_sm = 20.;
    t.border = palette.border;
    t.font_size_sm = 12.;
    t.background = palette.background;
    ui.with_theme(t, |ui| {
        filters(ui, s);
        if !s.prepare_views(ui) {
            center(ui, "正在整理文件列表…");
            return;
        }
        if history_height.is_some() {
            changes::staging(ui, s, &mut files, &mut staged);
            return;
        }
        ui.resizable(&mut height)
            .vertical()
            .size_second()
            .min(142)
            .max(340)
            .min_rest(MIN_STAGING_HEIGHT)
            .first(|ui| changes::staging(ui, s, &mut files, &mut staged))
            .second(|ui| panel(ui, s));
    });
    s.editor.file_ratio = Some(files / width);
    s.editor.staged_ratio = Some(staged / rows);
    s.editor.height = Some(height);
}

pub(super) fn file_menus(
    ui: &mut Ui<'_>,
    by_path: &mut bool,
    short_paths: &mut bool,
    history: bool,
) {
    let order = match (history, *by_path) {
        (true, false) => "按文件状态排序",
        (true, true) => "按路径排序",
        (false, false) => "待定的文件，按文件状态排序",
        (false, true) => "待定的文件，按路径排序",
    };
    let sort = ui
        .button(order)
        .icon_end(I::ChevronDown)
        .small()
        .outline()
        .when(history, |b| b.w(144))
        .response();
    ui.dropdown_menu(&sort).children(|ui| {
        for (path, text) in [(false, "按文件状态排序"), (true, "按路径排序")] {
            if ui.menu_item(text).checked(path == *by_path).clicked() {
                *by_path = path;
            }
        }
    });
    let paths = ui
        .button("")
        .icon(I::List)
        .icon_end(I::ChevronDown)
        .small()
        .outline()
        .when(history, |b| b.w(44))
        .aria_label("文件列表显示方式")
        .response();
    ui.dropdown_menu(&paths).children(|ui| {
        for (short, text) in [(false, "显示完整相对路径"), (true, "仅文件名")] {
            if ui.menu_item(text).checked(short == *short_paths).clicked() {
                *short_paths = short;
            }
        }
    });
}

fn filters(ui: &mut Ui<'_>, s: &mut State) {
    let palette = colors(ui);
    let bar = ui.row().w_fill().h(FILTER_HEIGHT).bg(palette.bar);
    bar.gap(4).px(4).children(|ui| {
        file_menus(ui, &mut s.editor.by_path, &mut s.editor.short_paths, false);
        if !s.repo.status.resolved.is_empty()
            && ui.button("已解决的冲突").small().outline().clicked()
        {
            ui.open_dialog("resolved");
        }
        ui.spacer();
        let search = Theme {
            control_height_sm: 24.,
            font_size_sm: 11.,
            radius: 0.,
            border: palette.shade(0x999999, 0x8397b0),
            ..ui.theme()
        };
        if ui.with_theme(search, |ui| {
            ui.text_input(&mut s.editor.search)
                .small()
                .w(250)
                .icon_end(I::Search)
                .clearable()
                .placeholder("搜索")
                .aria_label("筛选更改的文件")
                .changed()
        }) {
            s.editor.marked.clear();
            if !s.selected_file().is_some_and(s.editor.file_filter()) {
                s.select(None);
            }
        }
    });
    rule(ui);
}

fn toggle_amend(s: &mut State) {
    s.editor.options.amend = !s.editor.options.amend;
    if let Some(previous) = s.repo.recent_messages.first() {
        if s.editor.options.amend && (s.draft.trim().is_empty() || s.draft == s.settings.template) {
            s.draft.clone_from(previous);
            s.editor.prefilled = true;
        } else if !s.editor.options.amend && s.editor.prefilled && &s.draft == previous {
            s.draft.clone_from(&s.settings.template);
        }
        if !s.editor.options.amend {
            s.editor.prefilled = false;
        }
    }
    s.editor.focus = true;
}
fn options(ui: &mut Ui<'_>, s: &mut State, amendable: bool) {
    let history = ui
        .button("")
        .outline()
        .small()
        .icon(I::Clock)
        .aria_label("最近的提交说明")
        .response();
    ui.dropdown_menu(&history).children(|ui| {
        if !s.settings.template.is_empty() && ui.menu_item("使用提交说明模板").clicked() {
            s.draft.clone_from(&s.settings.template);
            s.editor.focus = true;
        }
        ui.menu_label("最近的提交说明");
        for msg in &s.repo.recent_messages {
            let title: String = msg
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(42)
                .collect();
            if ui.menu_item(title).clicked() {
                s.draft.clone_from(msg);
                s.editor.focus = true;
            }
        }
    });
    let opts = ui
        .button("提交选项…")
        .icon_end(I::ChevronDown)
        .small()
        .outline()
        .response();
    ui.dropdown_menu(&opts).children(|ui| {
        if ui
            .menu_item("修改最后一次提交")
            .checked(s.editor.options.amend)
            .disabled(!amendable)
            .clicked()
        {
            toggle_amend(s);
        }
        if ui
            .menu_item("绕过提交钩子")
            .checked(s.editor.options.skip_hooks)
            .clicked()
        {
            s.editor.options.skip_hooks = !s.editor.options.skip_hooks;
        }
        if ui
            .menu_item("签名提交")
            .checked(s.editor.options.sign)
            .clicked()
        {
            s.editor.options.sign = !s.editor.options.sign;
        }
        if ui
            .menu_item("创建拉取请求")
            .checked(s.editor.pull_request)
            .disabled(s.repo.comparison.is_none())
            .clicked()
        {
            s.editor.pull_request = !s.editor.pull_request;
            if s.editor.pull_request {
                s.editor.push = true;
            }
        }
    });
}
fn panel(ui: &mut Ui<'_>, s: &mut State) {
    let palette = colors(ui);
    let amendable = !s.repo.current().oid.is_empty()
        && s.repo.current().merge.is_none()
        && !s.repo.current().rebasing;
    ui.column()
        .fill()
        .bg(palette.bar)
        .px(10)
        .py(5)
        .gap(4)
        .children(|ui| {
            ui.row().w_fill().h(26).gap(6).children(|ui| {
                ui.row()
                    .size(25, 25)
                    .bg(palette.shade(0xc6c6c6, 0x54657b))
                    .center()
                    .children(|ui| {
                        ui.icon(I::User).size(21).text_color(WHITE);
                    });
                ui.text(&s.repo.author).font_bold().w_fill().truncate();
                if let Some(label) = s.busy_label() {
                    ui.text(format_args!("正在{label}…"))
                        .text_color(palette.blue)
                        .text_size(12);
                }
                if s.editor.options.skip_hooks {
                    ui.text("绕过钩子").text_color(palette.red).text_size(12);
                }
                if s.editor.options.sign {
                    ui.text("签名提交").text_color(palette.blue).text_size(12);
                }
                if s.editor.pull_request {
                    ui.text("推送后打开 GitHub")
                        .text_color(palette.blue)
                        .text_size(12);
                }
                options(ui, s, amendable);
            });
            ui.column().fill().pl(31).gap(5).children(|ui| {
                let input = ui.textarea(&mut s.draft).w_fill().h_fill().response();
                if s.editor.focus {
                    ui.focus(&input);
                    s.editor.focus = false;
                }
                ui.row().w_fill().h(24).gap(16).children(|ui| {
                    let upstream = &s.repo.status.upstream;
                    let label = if upstream.is_empty() {
                        "立即推送变更（无上游）".to_owned()
                    } else {
                        format!("立即推送变更到 {upstream}")
                    };
                    let can_push = s.repo.push_target().is_some();
                    ui.row().disabled(!can_push).max_w(270).children(|ui| {
                        if ui.checkbox(&mut s.editor.push, label).changed() && !s.editor.push {
                            s.editor.pull_request = false;
                        }
                    });
                    let mut amend = s.editor.options.amend;
                    ui.row().disabled(!amendable).children(|ui| {
                        if ui.checkbox(&mut amend, "修改最后一次提交").changed() {
                            toggle_amend(s);
                        }
                    });
                    ui.spacer();
                    let status = &s.repo.status;
                    let disabled = s.locked()
                        || status.head.rebasing
                        || s.draft.trim().is_empty()
                        || s.draft == s.settings.template
                        || status.conflicts != 0
                        || (status.staged.is_empty()
                            && status.head.merge.is_none()
                            && !s.editor.options.amend);
                    if status.conflicts != 0 {
                        ui.text("请先解决冲突")
                            .text_color(palette.red)
                            .text_size(12);
                    }
                    if ui
                        .button("提交")
                        .small()
                        .outline()
                        .w(72)
                        .disabled(disabled)
                        .clicked()
                    {
                        if s.editor.options.amend
                            || s.editor.options.skip_hooks
                            || s.editor.push
                            || !s.editor.search.trim().is_empty()
                        {
                            ui.open_dialog("confirm-commit");
                        } else {
                            submit(s);
                        }
                    }
                });
            });
        });
}
fn submit(s: &mut State) {
    s.request(Job::Write(Action::Commit {
        options: s.editor.options.clone(),
        message: s.draft.clone(),
        index: s.repo.status.index.clone(),
    }));
}
pub fn dialogs(ui: &mut Ui<'_>, s: &mut State) {
    let palette = colors(ui);
    ui.dialog("confirm-commit")
        .title("确认提交选项")
        .children(|ui| {
            branch_line(
                ui,
                s.repo.current(),
                "",
                format_args!("   ·   {} 个已暂存文件", s.repo.status.staged.len()),
            );
            if !s.editor.search.trim().is_empty() {
                ui.text("提交会包含整个暂存区，包括当前搜索结果中未显示的文件。")
                    .text_color(palette.red)
                    .w_fill();
            }
            if s.editor.options.amend {
                ui.text(format_args!(
                    "将替换最后一次提交 {}，提交 ID 会改变。",
                    git::short(&s.repo.current().oid)
                ))
                .w_fill()
                .text_color(palette.red);
            }
            if s.editor.options.skip_hooks {
                ui.text("本次将跳过 pre-commit 和 commit-msg 钩子。")
                    .w_fill()
                    .text_color(palette.red);
            }
            if s.editor.push {
                ui.text(format_args!(
                    "提交成功后推送到 {}，不强制推送。",
                    s.repo.status.upstream
                ))
                .w_fill();
            }
            if s.editor.pull_request {
                ui.text("推送成功后打开 GitHub 比较页，由你确认创建拉取请求。")
                    .w_fill();
            }
            if dialogs::buttons(ui, "confirm-commit", "确认提交", s.locked()) {
                submit(s);
            }
        });
    ui.dialog("discard-hunk").title("丢弃区块").children(|ui| {
        if let Some(hunk) = &s.editor.discard {
            ui.text(format_args!("{}   ·   {}", hunk.file.path, hunk.label()))
                .font_semibold()
                .w_fill();
            ui.text("该区块未暂存的修改将永久丢失，其他区块会保留。")
                .text_color(palette.red)
                .w_fill();
            if dialogs::buttons(ui, "discard-hunk", "确认丢弃", s.locked()) {
                s.request(Job::Write(Action::Hunk(git::HunkOp::Discard, hunk.clone())));
            }
        }
    });
}
