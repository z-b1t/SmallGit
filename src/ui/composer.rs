use super::*;
use std::collections::BTreeSet;

pub const BAR: Color = Color::hex(0xf5f5f5);
pub const BORDER: Color = Color::hex(0xd0d0d0);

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
    pub hide_numbers: bool,
    pub discard: Option<git::Hunk>,
    pub marked: BTreeSet<usize>,
    pub anchor: usize,
    width: f32,
    staged: f32,
    height: f32,
    last_area: (f32, f32),
}
impl Editor {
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

pub fn page(ui: &mut Ui<'_>, s: &mut State, sidebar: f32) {
    let (w, h) = ui.window_size();
    let mut height = s.editor.height.max(142.);
    if s.editor.height == 0. {
        height = 157.;
    }
    let width = (w - sidebar - 5.).max(560.);
    let top = h
        - TITLE_HEIGHT as f32
        - 122.
        - 30.
        - height
        - 4.
        - if s.repo.current().merge.is_some() {
            36.
        } else {
            0.
        };
    let old = s.editor.last_area;
    let mut files = if old.0 > 0. {
        s.editor.width * width / old.0
    } else {
        width / 2.
    };
    let mut staged = if old.1 > 0. {
        s.editor.staged * top / old.1
    } else {
        top / 2.
    };
    s.editor.last_area = (width, top);
    let mut t = ui.theme();
    t.radius = 1.;
    t.control_height_sm = 20.;
    t.border = BORDER;
    t.font_size_sm = 12.;
    t.background = WHITE;
    ui.with_theme(t, |ui| {
        filters(ui, s);
        ui.resizable(&mut height)
            .vertical()
            .size_second()
            .min(142)
            .max(340)
            .min_rest(188)
            .first(|ui| changes::show(ui, s, &mut files, &mut staged))
            .second(|ui| panel(ui, s));
    });
    s.editor.width = files;
    s.editor.staged = staged;
    s.editor.height = height;
}

fn filters(ui: &mut Ui<'_>, s: &mut State) {
    ui.row().w_fill().h(28).bg(BAR).gap(4).px(4).children(|ui| {
        let order = if s.editor.by_path {
            "待定的文件，按路径排序"
        } else {
            "待定的文件，按文件状态排序"
        };
        let trigger = ui
            .button(order)
            .icon_end(I::ChevronDown)
            .outline()
            .small()
            .response();
        ui.dropdown_menu(&trigger).children(|ui| {
            for (path, text) in [(false, "按文件状态排序"), (true, "按路径排序")] {
                if ui
                    .menu_item(text)
                    .checked(path == s.editor.by_path)
                    .clicked()
                {
                    s.editor.by_path = path;
                }
            }
        });
        let view = ui
            .button("")
            .icon(I::List)
            .icon_end(I::ChevronDown)
            .outline()
            .small()
            .aria_label("文件列表显示方式")
            .response();
        ui.dropdown_menu(&view).children(|ui| {
            for (short, text) in [(false, "显示完整相对路径"), (true, "仅显示文件名")]
            {
                if ui
                    .menu_item(text)
                    .checked(short == s.editor.short_paths)
                    .clicked()
                {
                    s.editor.short_paths = short;
                }
            }
        });
        ui.spacer();
        if ui
            .text_input(&mut s.editor.search)
            .small()
            .w(246)
            .icon(I::Search)
            .clearable()
            .placeholder("搜索")
            .changed()
        {
            s.editor.marked.clear();
            let q = s.editor.search.trim().to_lowercase();
            if !s
                .selected_file()
                .is_some_and(|f| f.label().to_lowercase().contains(&q))
            {
                let next = [Source::Work, Source::Index].into_iter().find_map(|src| {
                    s.list(&src)
                        .iter()
                        .position(|f| f.label().to_lowercase().contains(&q))
                        .map(|i| (src, i))
                });
                if let Some((src, n)) = next {
                    s.choose(src, n);
                } else {
                    s.selected = None;
                }
            }
        }
    });
    rule(ui);
}

fn toggle_amend(s: &mut State) {
    s.editor.options.amend = !s.editor.options.amend;
    if let Some(previous) = s.repo.recent_messages.first() {
        if s.editor.options.amend && s.draft.trim().is_empty() {
            s.draft.clone_from(previous);
            s.editor.prefilled = true;
        } else if !s.editor.options.amend && s.editor.prefilled && &s.draft == previous {
            s.draft.clear();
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
    let amendable = !s.repo.current().oid.is_empty() && s.repo.current().merge.is_none();
    ui.column()
        .fill()
        .bg(BAR)
        .px(10)
        .py(5)
        .gap(4)
        .children(|ui| {
            ui.row().w_fill().h(26).gap(6).children(|ui| {
                ui.row()
                    .size(25, 25)
                    .bg(Color::hex(0xc6c6c6))
                    .center()
                    .children(|ui| {
                        ui.icon(I::User).size(21).text_color(WHITE);
                    });
                ui.text(&s.repo.author).font_bold().w_fill().truncate();
                if let Some(label) = s.busy_label() {
                    ui.text(format_args!("正在{label}…"))
                        .text_color(BLUE)
                        .text_size(12);
                }
                if s.editor.options.skip_hooks {
                    ui.text("绕过钩子").text_color(RED).text_size(12);
                }
                if s.editor.options.sign {
                    ui.text("签名提交").text_color(BLUE).text_size(12);
                }
                if s.editor.pull_request {
                    ui.text("推送后打开 GitHub").text_color(BLUE).text_size(12);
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
                        || s.draft.trim().is_empty()
                        || status.conflicts != 0
                        || (status.staged.is_empty()
                            && status.head.merge.is_none()
                            && !s.editor.options.amend);
                    if status.conflicts != 0 {
                        ui.text("请先解决冲突").text_color(RED).text_size(12);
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
    ui.dialog("confirm-commit")
        .title("确认提交选项")
        .children(|ui| {
            ui.text(format_args!(
                "{}   ·   {} 个已暂存文件",
                s.repo.current().label(),
                s.repo.status.staged.len()
            ))
            .font_semibold()
            .w_fill();
            if !s.editor.search.trim().is_empty() {
                ui.text("提交会包含整个暂存区，包括当前搜索结果中未显示的文件。")
                    .text_color(RED)
                    .w_fill();
            }
            if s.editor.options.amend {
                ui.text(format_args!(
                    "将替换最后一次提交 {}，提交 ID 会改变。",
                    git::short(&s.repo.current().oid)
                ))
                .w_fill()
                .text_color(RED);
            }
            if s.editor.options.skip_hooks {
                ui.text("本次将跳过 pre-commit 和 commit-msg 钩子。")
                    .w_fill()
                    .text_color(RED);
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
                .text_color(RED)
                .w_fill();
            if dialogs::buttons(ui, "discard-hunk", "确认丢弃", s.locked()) {
                s.request(Job::Write(Action::Hunk(git::HunkOp::Discard, hunk.clone())));
            }
        }
    });
}
