use super::*;
use git::{RemoteEdit, RepositoryConfig};

pub struct Form {
    config: RepositoryConfig,
    selected: Option<usize>,
    page: usize,
    editing: RemoteEdit,
    error: String,
}

impl From<RepositoryConfig> for Form {
    fn from(config: RepositoryConfig) -> Self {
        Self {
            config,
            page: 0,
            selected: None,
            editing: RemoteEdit::default(),
            error: String::new(),
        }
    }
}

impl Form {
    fn edit(&mut self, ui: &mut Ui<'_>, selected: Option<usize>) {
        self.selected = selected;
        self.editing = selected
            .map(|i| self.config.remotes[i].clone())
            .unwrap_or_default();
        if self.config.remotes.is_empty() && self.config.removed().next().is_none() {
            self.editing.name = "origin".into();
        }
        self.error.clear();
        ui.open_dialog("remote-edit");
    }

    fn remotes(&mut self, ui: &mut Ui<'_>) {
        let palette = colors(ui);
        ui.text("远程仓库路径").font_medium();
        let list = ui.column().w_fill().border(1, palette.line).gap(0);
        list.children(|ui| {
            ui.row()
                .w_fill()
                .h(25)
                .px(10)
                .gap(8)
                .bg(palette.panel)
                .children(|ui| {
                    ui.text("名称").w(136);
                    ui.text("路径").w_fill();
                });
            rule(ui);
            if self.config.remotes.is_empty() {
                ui.row().w_fill().h(127).center().children(|ui| {
                    ui.text("尚未添加远程仓库").muted();
                });
            } else {
                ui.list(self.config.remotes.len())
                    .fill()
                    .h(127)
                    .row_height(26)
                    .show(|ui, i| {
                        let item = &self.config.remotes[i];
                        let (_, r) = ui
                            .row()
                            .fill()
                            .px(10)
                            .gap(8)
                            .bg(if self.selected == Some(i) {
                                palette.hover
                            } else {
                                palette.background
                            })
                            .hover(|r| r.bg(palette.panel))
                            .children_with_response(|ui| {
                                ui.text(&item.name).w(136).truncate();
                                ui.text(&item.url).w_fill().truncate();
                            });
                        if r.double_clicked() {
                            self.edit(ui, Some(i));
                        } else if r.clicked() {
                            self.selected = Some(i);
                        }
                    });
            }
        });
        ui.row().w_fill().gap(6).children(|ui| {
            if ui.button("添加").icon(I::Plus).outline().clicked() {
                self.edit(ui, None);
            }
            if ui
                .button("编辑")
                .icon(I::Edit)
                .outline()
                .disabled(self.selected.is_none())
                .clicked()
            {
                self.edit(ui, self.selected);
            }
            if ui
                .button("移除")
                .icon(I::Minus)
                .outline()
                .disabled(self.selected.is_none())
                .clicked()
                && let Some(i) = self.selected.take()
            {
                self.config.remotes.remove(i);
            }
        });
        let count = self.config.removed().count();
        if count != 0 {
            ui.text(format_args!(
                "确定后将移除 {count} 个远程及其本地跟踪引用。远端仓库会保留。"
            ))
            .w_fill()
            .text_color(palette.red);
        }
    }

    fn advanced(&mut self, ui: &mut Ui<'_>, repo: &Repo) {
        ui.text("当前仓库的提交身份").font_semibold();
        let id = &mut self.config.identity;
        for (name, field) in [("用户名", &mut id.name), ("邮箱", &mut id.email)] {
            ui.row().w_fill().gap(9).children(|ui| {
                label(ui, name, 68);
                ui.text_input(field)
                    .w_fill()
                    .aria_label(name)
                    .placeholder("留空以沿用上级设置");
            });
        }
        ui.text(format_args!("当前作者    {}", repo.author))
            .w_fill()
            .truncate()
            .muted();
        rule(ui);
        ui.text("工作区位置").font_medium();
        ui.text(repo.root.display()).w_fill().selectable();
    }

    fn editor(&mut self, ui: &mut Ui<'_>) {
        let palette = colors(ui);
        let title = if self.selected.is_some() {
            "编辑远程仓库"
        } else {
            "添加远程仓库"
        };
        ui.dialog("remote-edit").title(title).children(|ui| {
            ui.text("名称");
            ui.text_input(&mut self.editing.name)
                .w_fill()
                .autofocus()
                .aria_label("远程名称")
                .placeholder("origin");
            ui.text("路径");
            ui.text_input(&mut self.editing.url)
                .w_fill()
                .aria_label("远程路径")
                .placeholder("HTTPS、SSH 或本地仓库绝对路径");
            ui.text("请勿在地址中填写密码或令牌。更改将在仓库设置中点击确定后生效。")
                .w_fill()
                .muted();
            if !self.error.is_empty() {
                ui.text(&self.error).w_fill().text_color(palette.red);
            }
            ui.row().w_fill().justify_end().gap(7).children(|ui| {
                if actions(ui, "remote-edit", "保存", false) {
                    let mut edit = self.editing.clone();
                    edit.name = edit.name.trim().into();
                    edit.url = edit.url.trim().into();
                    if let Err(e) = self.config.validate(&edit, self.selected) {
                        self.error = e;
                        return;
                    }
                    if let Some(i) = self.selected {
                        self.config.remotes[i] = edit;
                    } else {
                        self.selected = Some(self.config.remotes.len());
                        self.config.remotes.push(edit);
                    }
                    ui.close_dialog("remote-edit");
                }
            });
        });
    }
}

pub(super) fn show(ui: &mut Ui<'_>, s: &mut State) {
    let palette = colors(ui);
    let locked = s.locked();
    let Some(form) = &mut s.forms.repository else {
        return;
    };
    if !ui.is_dialog_open("repository") {
        s.forms.repository = None;
        return;
    }
    let mut job = None;
    panel(ui, "repository", "仓库设置", 625., |ui| {
        tabs(
            ui,
            &mut form.page,
            &[(I::Cloud, "远程仓库"), (I::Settings, "高级")],
        );
        ui.column()
            .w_fill()
            .min_h(232)
            .bg(palette.background)
            .border(1, palette.edge)
            .p(9)
            .gap(7)
            .children(|ui| {
                if form.page == 0 {
                    form.remotes(ui);
                } else {
                    form.advanced(ui, &s.repo);
                }
            });
        ui.row().w_fill().gap(7).children(|ui| {
            if ui
                .button("编辑配置文件…")
                .outline()
                .disabled(locked)
                .clicked()
            {
                job = Some(Job::External(external::Open::Config, s.repo.root.clone()));
            }
            ui.spacer();
            if actions(ui, "repository", "确定", locked) {
                ui.close_dialog("repository");
                job = Some(Job::Write(Action::Configure(Box::new(form.config.clone()))));
            }
        });
    });
    form.editor(ui);
    if let Some(job) = job {
        s.request(job);
    }
}
