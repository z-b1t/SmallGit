use super::*;
use git::{Reference, WorktreeStart};

#[derive(Default, PartialEq, Clone, Copy)]
enum Mode {
    #[default]
    New,
    Existing,
    Detached,
}

#[derive(Default)]
pub(in crate::ui) struct Form {
    mode: Mode,
    revision: String,
    branch: String,
    existing: String,
    parent: String,
    directory: String,
    custom: bool,
    pub open: bool,
}

impl Forms {
    pub fn open_worktree(
        &mut self,
        ui: &mut Ui<'_>,
        repo: &Repo,
        source: Option<&Reference>,
        oid: Option<&str>,
    ) {
        let mut form = Form {
            revision: oid.unwrap_or("HEAD").into(),
            parent: repo
                .main_root()
                .parent()
                .map(|p| {
                    p.to_string_lossy()
                        .replace('/', std::path::MAIN_SEPARATOR_STR)
                })
                .unwrap_or_default(),
            open: true,
            ..Default::default()
        };
        if let Some(r) = source {
            form.revision.clone_from(&r.key);
            if r.group == 0 && repo.branch_worktree(&r.name).is_none() {
                form.mode = Mode::Existing;
                form.existing.clone_from(&r.name);
            }
            if let Some((_, name)) = repo.remote_branch(r) {
                form.branch = name.into();
            }
        }
        self.worktree = form;
        ui.open_dialog("worktree");
    }
}

impl Form {
    fn fields(&mut self, ui: &mut Ui<'_>, repo: &Repo) -> Option<Action> {
        let palette = colors(ui);
        ui.row().w_fill().gap(12).children(|ui| {
            label(ui, "创建方式", 70);
            ui.radio(&mut self.mode, Mode::New, "新建分支");
            ui.radio(&mut self.mode, Mode::Existing, "已有分支");
            ui.radio(&mut self.mode, Mode::Detached, "分离 HEAD");
        });
        let existing = self.mode == Mode::Existing;
        if existing {
            let choices: Vec<_> = repo
                .available_branches()
                .map(|r| (r.name.clone(), r.name.as_str()))
                .collect();
            ui.row().w_fill().gap(12).children(|ui| {
                label(ui, "本地分支", 70);
                if choices.is_empty() {
                    ui.text("没有可用的本地分支。").muted();
                    return;
                }
                ui.combobox(&mut self.existing, &choices)
                    .placeholder("选择未被占用的分支")
                    .w_fill();
            });
        }
        if !existing {
            ui.row().w_fill().gap(12).children(|ui| {
                label(ui, "起始位置", 70);
                ui.text_input(&mut self.revision)
                    .aria_label("工作树起始位置")
                    .placeholder("提交 ID、分支或标签")
                    .w_fill();
                let trigger = ui
                    .button("…")
                    .aria_label("选择起始位置")
                    .outline()
                    .response();
                ui.dropdown_menu(&trigger).children(|ui| {
                    if ui
                        .menu_item(format_args!("HEAD · {}", repo.current().label()))
                        .clicked()
                    {
                        self.revision = "HEAD".into();
                    }
                    for r in repo.refs.iter().filter(|r| r.group <= 2) {
                        if ui.menu_item(&r.key).clicked() {
                            self.revision.clone_from(&r.key);
                            if self.branch.is_empty()
                                && let Some((_, name)) = repo.remote_branch(r)
                            {
                                self.branch = name.into();
                            }
                        }
                    }
                });
            });
        }
        let revision = self.revision.trim();
        let remote = repo
            .refs
            .iter()
            .find(|r| r.group == 2 && (r.key == revision || r.name == revision));
        if self.mode == Mode::New {
            ui.row().w_fill().gap(12).children(|ui| {
                label(ui, "新分支", 70);
                ui.text_input(&mut self.branch)
                    .aria_label("工作树新分支")
                    .w_fill()
                    .autofocus();
            });
            if let Some(r) = remote {
                ui.row().pl(82).children(|ui| {
                    ui.text(format_args!("跟踪远程分支 {}", r.name)).muted();
                });
            }
        }
        ui.row().w_fill().gap(12).children(|ui| {
            label(ui, "父目录", 70);
            ui.text_input(&mut self.parent)
                .aria_label("工作树父目录")
                .w_fill();
            if ui.button("选择…").outline().clicked() {
                ui.show_file_dialog(
                    "worktree-parent",
                    cpui::FileDialog::open_folder().title("选择工作树的父目录"),
                );
            }
        });
        let branch = self.branch.trim();
        if !self.custom {
            let suffix = match self.mode {
                Mode::New => branch,
                Mode::Existing => &self.existing,
                Mode::Detached if revision == "HEAD" => git::short(&repo.current().oid),
                Mode::Detached
                    if revision.len() >= 40 && revision.bytes().all(|b| b.is_ascii_hexdigit()) =>
                {
                    git::short(revision)
                }
                Mode::Detached => revision.rsplit('/').next().unwrap_or_default(),
            };
            self.directory = format!(
                "{}-{}",
                repo.main_root()
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy(),
                suffix.replace('/', "-")
            );
        }
        ui.row().w_fill().gap(12).children(|ui| {
            label(ui, "目录名称", 70);
            if ui
                .text_input(&mut self.directory)
                .aria_label("工作树目录名称")
                .w_fill()
                .changed()
            {
                self.custom = true;
            }
        });
        let name = self.directory.trim();
        let parent = PathBuf::from(self.parent.trim().trim_matches('"'));
        let path = parent.join(name);
        let target = repo.available_branches().find(|r| r.name == self.existing);
        let duplicate =
            self.mode == Mode::New && repo.refs.iter().any(|r| r.group == 0 && r.name == branch);
        ui.column().w_fill().pl(82).gap(6).children(|ui| {
            ui.text(path.display())
                .w_fill()
                .selectable()
                .text_color(palette.blue);
            if duplicate {
                ui.text("同名本地分支已存在。").text_color(palette.red);
            }
            if repo.current().oid.is_empty() {
                ui.text("请先完成首次提交。").text_color(palette.red);
            }
            ui.checkbox(&mut self.open, "创建后自动打开");
        });
        let blocked = repo.current().oid.is_empty()
            || duplicate
            || !parent.is_absolute()
            || matches!(name, "" | "." | "..")
            || name.contains(['/', '\\', ':'])
            || name.ends_with('.')
            || existing && target.is_none()
            || !existing && revision.is_empty()
            || self.mode == Mode::New && branch.is_empty();
        if !buttons(ui, "worktree", "创建", blocked) {
            return None;
        }
        let start = match self.mode {
            Mode::Existing => WorktreeStart::Existing(target?.clone()),
            Mode::New => WorktreeStart::New {
                branch: branch.into(),
                revision: remote.map_or(revision, |r| &r.key).into(),
            },
            Mode::Detached => WorktreeStart::Detached(revision.into()),
        };
        Some(Action::AddWorktree { path, start })
    }
}

pub(super) fn show(ui: &mut Ui<'_>, s: &mut State, tabs: &Tabs) {
    if let Some(parent) = ui
        .file_dialog_result("worktree-parent")
        .and_then(|paths| paths.first())
    {
        s.forms.worktree.parent = parent.display().to_string();
    }
    panel(ui, "worktree", "创建工作树", 610., |ui| {
        if let Some(action) = s.forms.worktree.fields(ui, &s.repo) {
            s.request(Job::Write(action));
        }
    });
    let palette = colors(ui);
    if let Some(plan) = &s.forms.removal {
        let remove = ui.dialog("remove-worktree").title("移除工作树").children(|ui| {
            ui.text(plan.tree.label()).font_semibold();
            ui.text(plan.tree.path.display()).selectable().w_fill();
            ui.text(match plan.tree.branch {
                Some(_) => "将删除整个工作树目录及其中的文件。本地分支和提交历史将保留。",
                None => "将删除整个工作树目录及其中的文件。若要保留分离 HEAD 上的提交，请先创建分支。",
            }).w_fill();
            if !plan.ignored.is_empty() {
                ui.text(format_args!("以下 {} 个被忽略的文件或目录也将删除", plan.ignored.len())).text_color(palette.red);
                ui.list(plan.ignored.len()).row_height(22).fill().h((plan.ignored.len().min(5)*22) as u32)
                    .show(|ui, i| {
                        ui.text(&plan.ignored[i]).w_fill().truncate().tooltip(&plan.ignored[i]);
                    });
            }
            if tabs.has_worktree_draft(&plan.tree.path) {
                ui.text("该工作树有未保存的提交说明草稿，移除后将丢失。").w_fill().text_color(palette.red);
            }
            buttons(ui, "remove-worktree", "确认移除", s.locked())
        });
        if !ui.is_dialog_open("remove-worktree") {
            let plan = s.forms.removal.take();
            if remove == Some(true)
                && let Some(plan) = plan
            {
                s.request(Job::Write(Action::RemoveWorktree(plan)));
            }
        }
    }
    ui.dialog("prune-worktrees")
        .title("清理失效工作树")
        .children(|ui| {
            let stale: Vec<_> = s.repo.worktrees.iter().filter(|t| t.prunable).collect();
            ui.text("将清理以下工作树记录，保留本地分支。请确认这些目录并非暂时离线。")
                .w_fill();
            ui.list(stale.len())
                .row_height(24)
                .fill()
                .h((stale.len().min(6) * 24) as u32)
                .show(|ui, i| {
                    ui.text(stale[i].path.display())
                        .w_fill()
                        .truncate()
                        .tooltip(stale[i].path.display());
                });
            if stale.iter().any(|t| tabs.has_worktree_draft(&t.path)) {
                ui.text("这些工作树中未保存的提交说明草稿将丢失。")
                    .w_fill()
                    .text_color(palette.red);
            }
            if buttons(
                ui,
                "prune-worktrees",
                "确认清理",
                s.locked() || stale.is_empty(),
            ) {
                s.request(Job::Write(Action::PruneWorktrees(
                    stale.into_iter().cloned().collect(),
                )));
            }
        });
}
