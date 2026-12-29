use super::*;
use git::{Identity, MergeMode, PullMode};
use smallgit::settings::{Compare, Editor, Terminal};
use std::{path::Path, sync::mpsc, thread};

pub const MERGE: [(MergeMode, &str); 3] = [
    (MergeMode::PreferFastForward, "优先快进"),
    (MergeMode::FastForwardOnly, "仅允许快进"),
    (MergeMode::NoFastForward, "创建合并提交"),
];

const PAGES: [(I, &str); 7] = [
    (I::GitBranch, "Git 与分支"),
    (I::User, "提交身份"),
    (I::Commit, "提交模板"),
    (I::FileDiff, "差异显示"),
    (I::Refresh, "刷新与性能"),
    (I::Terminal, "外部工具"),
    (I::Palette, "外观"),
];

pub struct Panel {
    file: Option<PathBuf>,
    warning: Option<String>,
    opened: bool,
    form: Form,
    saving: Option<mpsc::Receiver<git::Result<Saved>>>,
}

#[derive(Default)]
struct Form {
    page: usize,
    values: Settings,
    error: String,
    version: String,
    checking: Option<mpsc::Receiver<Probe>>,
    checked_path: String,
    identities: Vec<Author>,
}

struct Probe {
    version: git::Result<String>,
    authors: Vec<git::Result<Identity>>,
}

struct Saved {
    identities: Vec<Author>,
    changed: bool,
    close: bool,
}
#[derive(Clone)]
struct Author {
    saved: Identity,
    edit: Identity,
    error: Option<String>,
}

impl Panel {
    pub fn load(file: Option<PathBuf>) -> (Arc<Settings>, Self) {
        let mut warning = None;
        let settings = file
            .as_deref()
            .map(Settings::load)
            .transpose()
            .unwrap_or_else(|e| {
                warning = Some(format!("无法读取 settings.toml，已使用默认设置。{e}"));
                None
            })
            .unwrap_or_default();
        (
            Arc::new(settings),
            Self {
                file,
                warning,
                opened: false,
                form: Form::default(),
                saving: None,
            },
        )
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, s: &mut State, tabs: &mut Tabs) {
        if let Some(warning) = self.warning.take() {
            ui.toast(warning);
        }
        if let Some(rx) = &self.saving {
            if !ui.is_dialog_open("settings") {
                ui.open_dialog("settings");
            }
            let result = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("保存设置的后台任务已停止，请核对配置。".to_string()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.saving = None;
                s.saving = false;
                match result {
                    Ok(saved) => {
                        self.form.identities = saved.identities;
                        self.form.error.clear();
                        if s.settings.dark != self.form.values.dark {
                            ui.set_theme(Theme {
                                motion: ui.theme().motion,
                                ..colors::theme(self.form.values.dark)
                            });
                        }
                        tabs.apply_settings(s, Arc::new(self.form.values.clone()), saved.changed);
                        if saved.close {
                            ui.close_dialog("settings");
                        } else {
                            self.form.probe(ui, s);
                            ui.toast("已应用设置").success();
                        }
                    }
                    Err(error) => self.form.error = error,
                }
            }
        }
        let open = ui.is_dialog_open("settings");
        if open && !self.opened {
            self.form = Form {
                values: (*s.settings).clone(),
                ..Form::default()
            };
            self.form.probe(ui, s);
        }
        self.opened = open;
        if open && self.saving.is_none() {
            self.form.poll();
        }
        // Give the sheet a single, full-height layout. Only the fields scroll.
        let base = ui.theme();
        let panel = Theme {
            spacing: 0.,
            ..base
        };
        let controls = Theme {
            control_height: base.control_height.max(32.),
            control_height_sm: base.control_height_sm.max(28.),
            font_size: base.font_size.max(14.),
            radius: 5.,
            ..base
        };
        let width = (ui.window_size().0 * 0.68).clamp(772., 880.);
        ui.with_theme(panel, |ui| {
            ui.sheet("settings").size(width).children(|ui| {
                ui.with_theme(controls, |ui| self.layout(ui, s));
            });
        });
    }

    fn layout(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        let palette = colors(ui);
        let form = &mut self.form;
        let compact = compact(ui);
        let bar_height = if compact { 60 } else { 68 };
        ui.row().fill().gap(0).disabled(s.saving).children(|ui| {
            navigation(ui, &mut form.page, bar_height);
            ui.column().w(1).h_fill().bg(palette.line).children(|_| {});
            ui.column().fill().gap(0).children(|ui| {
                ui.row()
                    .w_fill()
                    .h(bar_height)
                    .pl(26)
                    .pr(18)
                    .children(|ui| {
                        ui.heading(PAGES[form.page].1).text_size(20).w_fill();
                        if ui
                            .button("关闭设置")
                            .icon(I::Close)
                            .icon_only()
                            .ghost()
                            .tooltip("关闭设置  Esc")
                            .clicked()
                        {
                            ui.close_dialog("settings");
                        }
                    });
                rule(ui);
                ui.key(form.page, |ui| {
                    ui.scroll().fill().children(|ui| {
                        ui.column()
                            .w_fill()
                            .px(26)
                            .py(if compact { 16 } else { 24 })
                            .gap(if compact { 14 } else { 24 })
                            .children(|ui| form.body(ui, s));
                    });
                });
                if form.identities.first().is_some_and(|a| a.edit != a.saved) {
                    warning(ui, "应用或确定时将更改全局 Git 身份。");
                }
                if !form.error.is_empty() {
                    warning(ui, &form.error);
                }
            });
        });
        rule(ui);
        ui.row()
            .w_fill()
            .h(bar_height)
            .disabled(s.saving)
            .pl(11)
            .pr(26)
            .gap(10)
            .children(|ui| {
                if ui
                    .button("恢复默认设置")
                    .icon(I::RotateCcw)
                    .ghost()
                    .tooltip("仅重置应用选项，保留 Git 身份")
                    .clicked()
                {
                    form.values = Settings::default();
                    form.error.clear();
                }
                ui.spacer();
                if ui.button("取消").outline().w(84).clicked() {
                    ui.close_dialog("settings");
                }
                let apply = ui
                    .button("应用")
                    .outline()
                    .w(84)
                    .disabled(s.locked())
                    .clicked();
                let ok = ui
                    .button("确定")
                    .primary()
                    .w(84)
                    .disabled(s.locked())
                    .clicked();
                if ok || apply {
                    let file = self.file.clone();
                    let git = form.git(s);
                    let new_git = form.values.git_path != s.settings.git_path;
                    let mut snapshot = Form {
                        values: form.values.clone(),
                        identities: form.identities.clone(),
                        ..Default::default()
                    };
                    let (tx, rx) = mpsc::channel();
                    self.saving = Some(rx);
                    form.checking = None;
                    s.saving = true;
                    let wake = ui.waker();
                    thread::spawn(move || {
                        let result =
                            snapshot
                                .save(file.as_deref(), git, new_git)
                                .map(|changed| Saved {
                                    identities: snapshot.identities,
                                    changed,
                                    close: ok,
                                });
                        let _ = tx.send(result);
                        wake.wake();
                    });
                }
            });
    }
}

fn compact(ui: &Ui<'_>) -> bool {
    ui.window_size().1 < 725.
}

fn navigation(ui: &mut Ui<'_>, page: &mut usize, bar_height: i32) {
    let palette = colors(ui);
    ui.column()
        .w(184)
        .h_fill()
        .bg(palette.panel)
        .px(12)
        .gap(4)
        .children(|ui| {
            ui.row()
                .w_fill()
                .h(bar_height)
                .pl(9)
                .gap(10)
                .children(|ui| {
                    ui.icon(I::Settings).size(21).text_color(palette.blue);
                    ui.heading("设置").text_size(20);
                });
            for (i, &(icon, title)) in PAGES.iter().enumerate() {
                if i == 0 || i == 3 {
                    ui.row()
                        .w_fill()
                        .pl(10)
                        .pt(if i == 0 { 10 } else { 22 })
                        .pb(5)
                        .children(|ui| {
                            ui.text(if i == 0 {
                                "仓库与提交"
                            } else {
                                "工作区"
                            })
                            .text_size(12)
                            .text_color(palette.muted)
                            .font_medium();
                        });
                }
                let t = Theme {
                    foreground: if i == *page {
                        palette.blue
                    } else {
                        palette.ink
                    },
                    muted_foreground: palette.muted,
                    muted: palette.shade(0xdceaff, 0x27476d),
                    row_height: 40.,
                    radius_sm: 6.,
                    ..ui.theme()
                };
                ui.with_theme(t, |ui| {
                    ui.sidebar_item(page, i, title).icon(icon);
                });
            }
        });
}

fn warning(ui: &mut Ui<'_>, message: &str) {
    let palette = colors(ui);
    ui.row()
        .w_fill()
        .px(24)
        .py(10)
        .gap(8)
        .bg(palette.shade(0xfff2f0, 0x49292f))
        .children(|ui| {
            ui.icon(I::Warning).size(16).text_color(palette.red);
            ui.text(message)
                .w_fill()
                .truncate()
                .tooltip(message)
                .selectable()
                .text_color(palette.red);
        });
}

impl Form {
    fn git(&self, s: &State) -> Git {
        let root = if s.ready() {
            s.repo.root.clone()
        } else {
            std::env::temp_dir()
        };
        Git::configured(root, Arc::new(self.values.clone()))
    }

    fn probe(&mut self, ui: &mut Ui<'_>, s: &State) {
        let git = self.git(s);
        let local = s.ready();
        let read_authors = self.values.git_path == s.settings.git_path;
        self.checked_path.clone_from(&self.values.git_path);
        let (tx, rx) = mpsc::channel();
        self.checking = Some(rx);
        let wake = ui.waker();
        thread::spawn(move || {
            let version = git.version();
            #[cfg(target_os = "macos")]
            let version =
                version.and_then(|v| Ok(format!("{v}  ·  {}", git.git_program()?.display())));
            let mut authors = Vec::new();
            if read_authors && version.is_ok() {
                authors.push(git.identity(false));
                if local {
                    authors.push(git.identity(true));
                }
            }
            let _ = tx.send(Probe { version, authors });
            wake.wake();
        });
    }

    fn poll(&mut self) {
        let Some(rx) = &self.checking else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Probe {
                version: Err("无法检测 Git。".into()),
                authors: vec![],
            },
        };
        self.checking = None;
        self.version = result.version.unwrap_or_else(|e| e);
        if !result.authors.is_empty() && !self.identities.iter().any(|a| a.saved != a.edit) {
            self.identities = result
                .authors
                .into_iter()
                .map(|id| {
                    let error = id.as_ref().err().cloned();
                    let saved = id.unwrap_or_default();
                    Author {
                        edit: saved.clone(),
                        saved,
                        error,
                    }
                })
                .collect();
        }
    }

    fn save(&mut self, file: Option<&Path>, git: Git, new_git: bool) -> git::Result<bool> {
        self.values.validate()?;
        for (name, path) in self.values.programs() {
            #[cfg(target_os = "macos")]
            if !(git::is_executable(Path::new(path))
                || matches!(name, "编辑器" | "终端") && external::is_app(Path::new(path)))
            {
                return Err(format!("请为{name}选择可执行程序。"));
            }
            #[cfg(not(target_os = "macos"))]
            if !Path::new(path).is_file() {
                return Err(format!("{name}程序不存在，请检查路径。"));
            }
        }
        let changed = self.identities.iter().any(|a| a.saved != a.edit);
        if new_git {
            if changed {
                return Err("请分开应用 Git 路径与身份的更改，避免写入其他配置。".into());
            }
            git.version()?;
            self.identities.clear();
        }
        let data = toml::to_string_pretty(&self.values).map_err(|e| e.to_string())?;
        let mut written: Vec<usize> = Vec::new();
        let result = (|| {
            for (i, author) in self.identities.iter().enumerate() {
                if author.edit != author.saved {
                    git.update_identity(i == 1, &author.saved, &author.edit)?;
                    written.push(i);
                }
            }
            if let Some(path) = file {
                library::save_records(path, &data).map_err(|e| format!("保存设置失败。{e}"))?;
            } else if !cfg!(test) {
                return Err("未找到本地应用数据目录。".to_string());
            }
            Ok(())
        })();
        if let Err(error) = result {
            for i in written.into_iter().rev() {
                let a = &self.identities[i];
                if git.update_identity(i == 1, &a.edit, &a.saved).is_err() {
                    return Err(format!("{error}。部分身份未能还原，请检查 Git 配置。"));
                }
            }
            return Err(error);
        }
        for a in &mut self.identities {
            a.saved.clone_from(&a.edit);
        }
        Ok(changed)
    }

    fn body(&mut self, ui: &mut Ui<'_>, s: &State) {
        match self.page {
            0 => self.git_page(ui, s),
            1 => self.authors(ui, s),
            2 => template(ui, &mut self.values),
            3 => differences(ui, &mut self.values),
            4 => performance(ui, &mut self.values),
            5 => tools(ui, &mut self.values),
            _ => appearance(ui, &mut self.values),
        }
    }

    fn git_page(&mut self, ui: &mut Ui<'_>, s: &State) {
        let palette = colors(ui);
        let v = &mut self.values;
        let mut detect = false;
        section(ui, "Git 可执行文件", |ui| {
            let placeholder = if cfg!(target_os = "macos") {
                "留空时自动查找 Homebrew 或系统 Git"
            } else {
                "留空时使用系统 PATH 中的 Git"
            };
            program(ui, "git", &mut v.git_path, placeholder);
            ui.row().w_fill().gap(8).children(|ui| {
                let (status, color, icon) = if self.checking.is_some() {
                    ("正在检测 Git…", palette.muted, I::Clock)
                } else if self.checked_path != v.git_path {
                    ("路径已更改，请检测版本。", palette.muted, I::Info)
                } else if let Some(version) = self.version.strip_prefix("git version ") {
                    (version, palette.teal, I::Success)
                } else {
                    (self.version.as_str(), palette.red, I::Warning)
                };
                ui.icon(icon).size(16).text_color(color);
                ui.text(status)
                    .w_fill()
                    .text_color(color)
                    .text_size(13)
                    .truncate()
                    .tooltip(status);
                if ui.button("自动检测").outline().small().w(86).clicked() {
                    #[cfg(target_os = "macos")]
                    Git::reset_auto_git();
                    v.git_path.clear();
                    detect = true;
                }
                detect |= ui.button("检测版本").outline().small().w(86).clicked();
            });
        });
        rule(ui);
        section(ui, "分支操作", |ui| {
            let merge_hint = match v.merge {
                MergeMode::PreferFastForward => "分支分叉时创建合并提交。",
                MergeMode::FastForwardOnly => "分支分叉时停止合并。",
                MergeMode::NoFastForward => "即使可以快进，也创建合并提交。",
            };
            choice(ui, "默认合并方式", merge_hint, &mut v.merge, &MERGE);
            let pull_hint = match v.pull {
                PullMode::FastForwardOnly => "分支分叉时停止拉取，保留本地提交。",
                PullMode::Merge => "优先快进，分叉时尝试合并。",
                PullMode::Rebase => "在远程分支上重放本地提交，提交 ID 可能改变。",
            };
            choice(
                ui,
                "默认拉取方式",
                pull_hint,
                &mut v.pull,
                &[
                    (PullMode::FastForwardOnly, "仅快进"),
                    (PullMode::Merge, "合并（Merge）"),
                    (PullMode::Rebase, "变基（Rebase）"),
                ],
            );
            if v.pull == PullMode::Rebase {
                note(ui, "遇到变基冲突时，请在终端继续或中止变基。");
            }
        });
        if detect {
            if !v.git_path.is_empty()
                && (!Path::new(&v.git_path).is_absolute()
                    || !Path::new(&v.git_path).is_file()
                    || (cfg!(windows) && !v.git_path.to_lowercase().ends_with(".exe")))
            {
                self.error = "请选择有效的 Git 可执行文件。".into();
            } else {
                self.error.clear();
                self.probe(ui, s);
            }
        }
    }

    fn authors(&mut self, ui: &mut Ui<'_>, s: &State) {
        let palette = colors(ui);
        if self.values.git_path != s.settings.git_path {
            note(ui, "请先应用 Git 路径更改，再编辑身份。");
            return;
        }
        if self.identities.is_empty() {
            note(
                ui,
                if self.checking.is_some() {
                    "正在读取 Git 身份…"
                } else {
                    "无法读取身份，请检查 Git 路径。"
                },
            );
            return;
        }
        for (i, a) in self.identities.iter_mut().enumerate() {
            if i != 0 {
                rule(ui);
            }
            let (scope, title, help) = if i == 0 {
                (
                    "全局",
                    "全局身份".to_string(),
                    "写入 Git 全局配置，适用于未单独设置身份的仓库。",
                )
            } else {
                (
                    "当前仓库",
                    format!("当前仓库 · {}", s.repo.name()),
                    "仓库身份优先。清空字段后，该项将沿用上级配置。",
                )
            };
            ui.key(i, |ui| {
                section(ui, &title, |ui| {
                    if let Some(error) = &a.error {
                        ui.text(error).text_color(palette.red).w_fill();
                        return;
                    }
                    hint(ui, help);
                    field(ui, scope, "用户名", &mut a.edit.name, "user.name");
                    field(ui, scope, "邮箱", &mut a.edit.email, "user.email");
                });
            });
        }
        if !s.ready() {
            note(ui, "打开仓库后，可为该仓库设置单独的提交身份。");
        }
    }
}

fn section(ui: &mut Ui<'_>, title: &str, content: impl FnOnce(&mut Ui<'_>)) {
    let gap = if compact(ui) { 11 } else { 16 };
    ui.column().w_fill().gap(gap).children(|ui| {
        ui.heading(title)
            .font_semibold()
            .w_fill()
            .truncate()
            .tooltip(title)
            .text_size(16);
        content(ui);
    });
}

fn hint(ui: &mut Ui<'_>, text: &str) {
    let palette = colors(ui);
    ui.text(text)
        .text_color(palette.muted)
        .w_fill()
        .text_size(13);
}

fn note(ui: &mut Ui<'_>, text: &str) {
    let palette = colors(ui);
    ui.row()
        .w_fill()
        .p(12)
        .gap(9)
        .bg(palette.panel)
        .rounded(6)
        .children(|ui| {
            ui.icon(I::Info).size(16).text_color(palette.blue);
            hint(ui, text);
        });
}

fn setting_row(ui: &mut Ui<'_>, label: &str, description: &str, control: impl FnOnce(&mut Ui<'_>)) {
    ui.row().w_fill().min_h(32).gap(18).children(|ui| {
        ui.column().w_fill().gap(4).children(|ui| {
            ui.text(label).font_medium().w_fill();
            if !description.is_empty() {
                hint(ui, description);
            }
        });
        control(ui);
    });
}

fn choice<T: Clone + PartialEq>(
    ui: &mut Ui<'_>,
    label: &str,
    description: &str,
    value: &mut T,
    items: &[(T, &str)],
) {
    setting_row(ui, label, description, |ui| {
        ui.select(value, items).w(210).aria_label(label);
    });
}

fn toggle(ui: &mut Ui<'_>, label: &str, description: &str, value: &mut bool) {
    setting_row(ui, label, description, |ui| {
        ui.switch(value, "").min_h(32).aria_label(label);
    });
}

fn field(ui: &mut Ui<'_>, scope: &str, label: &str, value: &mut String, placeholder: &str) {
    ui.row().w_fill().gap(10).children(|ui| {
        ui.text(label).w(78);
        ui.text_input(value)
            .w_fill()
            .placeholder(placeholder)
            .aria_label(format_args!("{scope}{label}"));
    });
}

fn program(ui: &mut Ui<'_>, key: &'static str, path: &mut String, placeholder: &str) {
    ui.key(key, |ui| {
        if let Some(cpui::FileDialogOutcome::Chosen(paths)) = ui.file_dialog_outcome(key)
            && let Some(first) = paths.first()
        {
            *path = first.to_string_lossy().into_owned();
        }
        ui.row().w_fill().gap(8).children(|ui| {
            ui.text_input(path)
                .w_fill()
                .aria_label(placeholder)
                .placeholder(placeholder)
                .clearable();
            if ui
                .button("浏览…")
                .w(86)
                .icon(I::FolderOpen)
                .outline()
                .clicked()
            {
                let picker = cpui::FileDialog::open_file().title("选择可执行文件");
                #[cfg(not(target_os = "macos"))]
                let picker = picker.filter("程序", &["exe"]);
                ui.show_file_dialog(key, picker);
            }
        });
    });
}

fn template(ui: &mut Ui<'_>, v: &mut Settings) {
    section(ui, "默认提交说明", |ui| {
        hint(
            ui,
            "打开仓库或提交成功后自动填入，保留已有草稿。留空可关闭模板。",
        );
        let height = (ui.window_size().1 - 345.).clamp(210., 540.);
        ui.textarea(&mut v.template)
            .w_fill()
            .h(height)
            .placeholder("输入提交说明模板")
            .aria_label("输入提交说明模板");
        note(
            ui,
            "请编辑模板内容后再提交。需要重新填入时，点击提交框旁的时钟图标。",
        );
    });
}

fn appearance(ui: &mut Ui<'_>, v: &mut Settings) {
    let palette = colors(ui);
    section(ui, "颜色主题", |ui| {
        ui.row().w_fill().gap(16).children(|ui| {
            for (label, sample) in [("浅色", &colors::LIGHT), ("深色", &colors::DARK)] {
                ui.column().w_fill().gap(10).children(|ui| {
                    let border = match v.dark == sample.dark {
                        true => palette.blue,
                        false => palette.line,
                    };
                    let (_, preview) = ui
                        .column()
                        .w_fill()
                        .gap(0)
                        .rounded(6)
                        .border(2, border)
                        .bg(sample.background)
                        .children_with_response(|ui| {
                            ui.row()
                                .w_fill()
                                .h(32)
                                .px(10)
                                .gap(7)
                                .rounded_t(4)
                                .bg(sample.header)
                                .text_color(WHITE)
                                .children(|ui| {
                                    ui.icon(I::Modules).size(15);
                                    ui.text("工作区  SmallGit").font_semibold();
                                    ui.icon(I::ChevronDown).size(14);
                                });
                            ui.row()
                                .w_fill()
                                .h(32)
                                .px(10)
                                .gap(6)
                                .bg(sample.panel)
                                .children(|ui| {
                                    ui.icon(I::GitBranch).size(15).text_color(sample.blue);
                                    ui.text("master").text_color(sample.ink);
                                });
                            ui.column().w_fill().p(10).gap(4).children(|ui| {
                                for (line, bg) in
                                    [("-  old", sample.deletion), ("+  new", sample.addition)]
                                {
                                    ui.row().w_fill().h(22).px(6).bg(bg).children(|ui| {
                                        ui.text(line).mono().text_color(sample.code);
                                    });
                                }
                            });
                        });
                    if preview.clicked() {
                        v.dark = sample.dark;
                    }
                    ui.radio(&mut v.dark, sample.dark, label);
                });
            }
        });
    });
}

fn differences(ui: &mut Ui<'_>, v: &mut Settings) {
    section(ui, "文本差异", |ui| {
        toggle(
            ui,
            "显示行号",
            "同时显示修改前后的行号。",
            &mut v.line_numbers,
        );
        toggle(
            ui,
            "显示空白字符",
            "用浅色圆点标出空格和制表符，不影响复制和暂存。",
            &mut v.show_spaces,
        );
        choice(
            ui,
            "上下文行数",
            "每处改动前后显示的未修改行数。",
            &mut v.context,
            &[
                (1, "1 行"),
                (3, "3 行"),
                (5, "5 行"),
                (10, "10 行"),
                (20, "20 行"),
            ],
        );
        toggle(
            ui,
            "忽略空白字符变化",
            "隐藏仅涉及空格或制表符的改动。",
            &mut v.ignore_space,
        );
    });
    rule(ui);
    section(ui, "效果预览", |ui| {
        diff_preview(ui, v);
        if v.ignore_space {
            note(ui, "已暂停区块操作。整文件暂存或丢弃仍包含所有空白改动。");
        }
    });
}

fn diff_preview(ui: &mut Ui<'_>, v: &Settings) {
    let palette = colors(ui);
    // The sample has three surrounding lines on either side of the edit.
    let before = [
        "fn update() {",
        "    let branch = current();",
        "    let remote = origin();",
    ];
    let after = ["    sync(branch, remote);", "    refresh();", "}"];
    ui.column()
        .w_fill()
        .gap(0)
        .py(5)
        .px(1)
        .border(1, palette.line)
        .rounded(5)
        .children(|ui| {
            let mut row = |number: usize, kind: char, text: &str| {
                let numbers = [
                    (kind != '+').then_some(number),
                    (kind != '-').then_some(number),
                ];
                changes::code_line(
                    ui,
                    v.line_numbers.then_some(numbers),
                    kind,
                    text,
                    v.show_spaces,
                    0.,
                );
            };
            let context = v.context.min(before.len());
            let first_change = if v.ignore_space { 3 } else { 2 };
            for (i, text) in before[..first_change]
                .iter()
                .enumerate()
                .skip(first_change.saturating_sub(context))
            {
                row(i + 1, ' ', text);
            }
            if !v.ignore_space {
                row(3, '-', "    let remote  = origin();");
            }
            row(4, '-', "    fetch();");
            if !v.ignore_space {
                row(3, '+', before[2]);
            }
            row(4, '+', "    fetch_updates();");
            for (i, text) in after.iter().take(context).enumerate() {
                row(i + 5, ' ', text);
            }
        });
}

fn performance(ui: &mut Ui<'_>, v: &mut Settings) {
    section(ui, "仓库刷新", |ui| {
        toggle(ui, "窗口重新获得焦点时刷新仓库", "", &mut v.refresh_focus);
        choice(
            ui,
            "自动获取远程更新",
            "依次获取当前工作区所有仓库的远程更新，不合并或推送。",
            &mut v.fetch_minutes,
            &[
                (0, "关闭"),
                (5, "每 5 分钟"),
                (10, "每 10 分钟"),
                (30, "每 30 分钟"),
                (60, "每 60 分钟"),
            ],
        );
    });
    rule(ui);
    section(ui, "历史与缓存", |ui| {
        choice(
            ui,
            "每次加载历史",
            "",
            &mut v.page,
            &[
                (100, "100 条"),
                (200, "200 条"),
                (500, "500 条"),
                (1000, "1000 条"),
            ],
        );
        choice(
            ui,
            "保留最近访问的标签",
            "",
            &mut v.cached_tabs,
            &[
                (0, "不缓存"),
                (1, "1 个"),
                (3, "3 个"),
                (5, "5 个"),
                (10, "10 个"),
            ],
        );
        toggle(ui, "启动后预加载其他仓库", "", &mut v.preload);
        ui.column().w_fill().disabled(!v.preload).children(|ui| {
            choice(
                ui,
                "预加载缓存上限",
                "按预加载数据估算，超出后在切换时读取。",
                &mut v.preload_mib,
                &[
                    (16, "16 MiB"),
                    (32, "32 MiB"),
                    (64, "64 MiB"),
                    (128, "128 MiB"),
                    (256, "256 MiB"),
                ],
            );
        });
    });
}

fn tools(ui: &mut Ui<'_>, v: &mut Settings) {
    let palette = colors(ui);
    section(ui, "默认程序", |ui| {
        choice(
            ui,
            "默认编辑器",
            "",
            &mut v.editor,
            &[
                (Editor::VSCode, "VS Code"),
                (Editor::Rider, "Rider"),
                #[cfg(not(target_os = "macos"))]
                (Editor::VisualStudio, "Visual Studio"),
                (Editor::Custom, "自定义"),
            ],
        );
        if v.editor == Editor::Custom {
            program(ui, "editor", &mut v.editor_path, "编辑器程序路径");
        }
        choice(
            ui,
            "默认终端",
            "",
            &mut v.terminal,
            &[
                #[cfg(target_os = "macos")]
                (Terminal::MacTerminal, "终端 (Terminal)"),
                #[cfg(not(target_os = "macos"))]
                (Terminal::PowerShell, "PowerShell"),
                #[cfg(not(target_os = "macos"))]
                (Terminal::CommandPrompt, "CMD"),
                #[cfg(not(target_os = "macos"))]
                (Terminal::GitBash, "Git Bash"),
                #[cfg(not(target_os = "macos"))]
                (Terminal::WindowsTerminal, "Windows Terminal"),
                (Terminal::Custom, "自定义"),
            ],
        );
        if v.terminal == Terminal::Custom {
            program(ui, "terminal", &mut v.terminal_path, "终端程序路径");
        }
        choice(
            ui,
            "差异比较工具",
            "",
            &mut v.compare,
            &[
                #[cfg(target_os = "macos")]
                (Compare::VSCode, "VS Code"),
                #[cfg(not(target_os = "macos"))]
                (Compare::BeyondCompare, "Beyond Compare"),
                #[cfg(not(target_os = "macos"))]
                (Compare::WinMerge, "WinMerge"),
                (Compare::Custom, "自定义"),
            ],
        );
        if v.compare == Compare::Custom {
            program(ui, "compare", &mut v.compare_path, "比较工具程序路径");
        }
        #[cfg(target_os = "macos")]
        hint(
            ui,
            "编辑器和终端可选 .app。比较和冲突工具请选择等待文件关闭后再退出的命令行程序。",
        );
        #[cfg(not(target_os = "macos"))]
        hint(
            ui,
            "「仓库 → 在终端中打开」使用默认终端。工具栏「Git 命令行」始终打开 Git Bash。",
        );
    });
    rule(ui);
    section(ui, "冲突解决工具", |ui| {
        program(ui, "conflict", &mut v.conflict_path, "选择程序，留空可关闭");
        ui.column().w_fill().gap(8).children(|ui| {
            ui.row().w_fill().gap(10).children(|ui| {
                ui.text("启动参数").font_medium();
                ui.text("每行一个参数，无需引号")
                    .text_color(palette.muted)
                    .text_size(12);
            });
            ui.textarea(&mut v.conflict_args)
                .w_fill()
                .h(94)
                .mono()
                .aria_label("冲突解决工具参数");
            ui.row().w_fill().gap(12).children(|ui| {
                for (token, meaning) in [
                    ("{base}", "共同祖先"),
                    ("{local}", "我方"),
                    ("{remote}", "对方"),
                    ("{merged}", "工作区文件"),
                ] {
                    ui.row().gap(4).children(|ui| {
                        ui.text(token).mono().text_size(12).text_color(palette.blue);
                        ui.text(meaning).text_size(12).text_color(palette.muted);
                    });
                }
            });
        });
        hint(
            ui,
            "右键冲突文件 → 解决冲突 → 打开外部合并工具。保存后请手动标记已解决。",
        );
    });
}
