use super::*;
use git::{PullMode, PullOptions, PushBranch};
mod compare;

// Share the network modal so shortcuts and automatic refresh remain suspended.
pub(super) enum Dialog {
    Transfer(Form),
    Delete(git::RemoteUrl, git::Reference),
    Compare(Box<compare::Comparison>),
}

struct Row {
    local: git::Reference,
    selected: bool,
    destination: String,
    track: bool,
}

pub(super) struct Form {
    kind: Network,
    remote: String,
    destination: String,
    options: PullOptions,
    rows: Vec<Row>,
    tags: bool,
    force: bool,
    pending: Option<Action>,
}

impl Form {
    fn new(kind: Network, remote: String, mode: PullMode) -> Self {
        Self {
            kind,
            remote,
            destination: String::new(),
            options: PullOptions::new(mode),
            rows: Vec::new(),
            force: false,
            tags: false,
            pending: None,
        }
    }

    fn select_remote(&mut self, repo: &Repo) {
        self.force = false;
        self.tags = false;
        self.destination = repo
            .push_target()
            .filter(|(r, _)| *r == self.remote)
            .map_or(&repo.current().branch[..], |(_, b)| b)
            .to_owned();
        if self.kind == Network::Push {
            self.rows = repo
                .refs
                .iter()
                .filter(|r| r.group == 0)
                .map(|r| {
                    let upstream = r.destination().filter(|(remote, _)| *remote == self.remote);
                    Row {
                        local: r.clone(),
                        selected: r.is_current_branch(repo.current()),
                        destination: upstream.map_or(&r.name[..], |(_, b)| b).to_owned(),
                        track: upstream.is_some() || r.upstream.is_empty(),
                    }
                })
                .collect();
        }
    }
}

pub fn open_network(ui: &mut Ui<'_>, s: &mut State, kind: Network) {
    let repo = &s.repo;
    let remote = repo
        .push_target()
        .map(|(remote, _)| remote.to_owned())
        .or_else(|| {
            repo.remotes
                .iter()
                .find(|r| *r == "origin")
                .or(repo.remotes.first())
                .cloned()
        })
        .unwrap_or_default();
    let mut form = Form::new(kind, remote, s.settings.pull);
    form.select_remote(repo);
    s.forms.network = Some(Dialog::Transfer(form));
    ui.open_dialog("network");
}

impl Forms {
    pub fn pull_from(
        &mut self,
        ui: &mut Ui<'_>,
        remote: &git::RemoteUrl,
        branch: &str,
        mode: PullMode,
    ) {
        let mut form = Form::new(Network::Pull, remote.name.clone(), mode);
        form.destination = branch.into();
        self.network = Some(Dialog::Transfer(form));
        ui.open_dialog("network");
    }

    pub fn confirm_remote_delete(
        &mut self,
        ui: &mut Ui<'_>,
        remote: &git::RemoteUrl,
        target: &git::Reference,
    ) {
        self.network = Some(Dialog::Delete(remote.clone(), target.clone()));
        ui.open_dialog("network");
    }

    pub fn compare(
        &mut self,
        ui: &mut Ui<'_>,
        repo: &Repo,
        target: &git::Reference,
        settings: &Arc<Settings>,
    ) {
        self.network = Some(Dialog::Compare(Box::new(compare::Comparison::new(
            ui, repo, target, settings,
        ))));
        ui.open_dialog("network");
    }

    pub fn comparing(&self) -> bool {
        matches!(&self.network, Some(Dialog::Compare(view)) if view.busy())
    }
}

fn push_branch_field(ui: &mut Ui<'_>, text: &mut String, branches: &[&str]) {
    ui.row().w_fill().gap(1).children(|ui| {
        ui.text_input(text)
            .w_fill()
            .aria_label("远程分支")
            .placeholder("输入或选择远程分支");
        let trigger = ui
            .button("")
            .icon(I::ChevronDown)
            .outline()
            .w(27)
            .disabled(branches.is_empty())
            .aria_label("选择远程分支")
            .response();
        ui.dropdown_menu(&trigger).children(|ui| {
            for &name in branches {
                if ui.menu_item(name).checked(text == name).clicked() {
                    *text = name.into();
                }
            }
        });
    });
}

fn pull(ui: &mut Ui<'_>, form: &mut Form, repo: &Repo, branches: &[&str]) -> bool {
    let palette = colors(ui);
    let refresh = ui.row().w_fill().gap(7).children(|ui| {
        label(ui, "要拉取的远程分支", 123);
        let mut choices: Vec<_> = branches.iter().map(|&name| (name, name)).collect();
        let mut selected = form.destination.as_str();
        if !branches.contains(&selected) {
            // Keep the preferred branch for the next fetch, but never pull an unlisted ref.
            selected = "";
            let hint = if branches.is_empty() {
                "暂无远程分支，请点击刷新"
            } else {
                "请选择远程分支"
            };
            choices.insert(0, ("", hint));
        }
        if ui
            .select(&mut selected, &choices)
            .aria_label("要拉取的远程分支")
            .w_fill()
            .disabled_options(&[""])
            .disabled(branches.is_empty())
            .changed()
        {
            form.destination = selected.to_owned();
        }
        ui.button("刷新")
            .outline()
            .icon(I::Refresh)
            .tooltip("获取远程更新并刷新分支")
            .clicked()
    });
    ui.row().w_fill().gap(7).children(|ui| {
        label(ui, "拉取到本地分支", 123);
        ui.text(repo.current().label())
            .w_fill()
            .truncate()
            .font_semibold();
    });
    let options = &mut form.options;
    ui.column()
        .w_fill()
        .bg(palette.background)
        .border(1, palette.edge)
        .px(12)
        .py(8)
        .gap(5)
        .children(|ui| {
            ui.row().w_fill().gap(12).children(|ui| {
                ui.text("拉取方式").font_semibold();
                ui.radio(&mut options.mode, PullMode::FastForwardOnly, "仅允许快进");
                ui.radio(&mut options.mode, PullMode::Merge, "合并");
                ui.radio(&mut options.mode, PullMode::Rebase, "用变基代替合并");
            });
            rule(ui);
            ui.column()
                .w_fill()
                .gap(4)
                .disabled(options.mode != PullMode::Merge)
                .children(|ui| {
                    ui.checkbox(&mut options.commit, "立即提交合并的改动");
                    ui.checkbox(&mut options.log, "在合并说明中包含被合并的提交信息");
                    ui.checkbox(&mut options.no_ff, "即使可以快进，也创建合并提交");
                });
            let (note, color) = if let Some(reason) = repo.status.merge_blocker(options.mode) {
                (reason, palette.red)
            } else {
                match options.mode {
                    PullMode::FastForwardOnly => ("分支已分叉时停止拉取。", palette.muted),
                    PullMode::Rebase => (
                        "变基会重写本地提交，自动贮藏并恢复已跟踪的修改，恢复后可能需要重新暂存。",
                        palette.red,
                    ),
                    PullMode::Merge if !options.commit && !options.no_ff => (
                        "快进时直接更新分支。若要在提交前检查结果，请同时勾选创建合并提交。",
                        palette.muted,
                    ),
                    PullMode::Merge => ("发生冲突时，请解决冲突后再完成合并。", palette.muted),
                }
            };
            ui.text(note).text_color(color).w_fill().text_size(12);
        });
    refresh
}

fn push(ui: &mut Ui<'_>, form: &mut Form, repo: &Repo, branches: &[&str]) {
    let palette = colors(ui);
    ui.column()
        .w_fill()
        .bg(palette.background)
        .border(1, palette.edge)
        .gap(0)
        .children(|ui| {
            ui.row()
                .w_fill()
                .bg(palette.panel)
                .px(9)
                .h(28)
                .gap(8)
                .children(|ui| {
                    ui.text("推送").w(42);
                    ui.text("本地分支").w_fill();
                    ui.text("远程分支").w_fill();
                    ui.text("跟踪").w(48);
                });
            rule(ui);
            ui.list(form.rows.len())
                .fill()
                .h(156)
                .row_height(32)
                .show(|ui, i| {
                    let row = &mut form.rows[i];
                    let local = &row.local;
                    ui.row()
                        .fill()
                        .px(9)
                        .gap(8)
                        .bg(if i % 2 == 0 {
                            palette.background
                        } else {
                            palette.panel
                        })
                        .children(|ui| {
                            ui.row().w(42).center().children(|ui| {
                                ui.checkbox(&mut row.selected, "")
                                    .aria_label(format_args!("推送 {}", local.name));
                            });
                            ui.text(&local.name)
                                .w_fill()
                                .truncate()
                                .when(local.is_current_branch(repo.current()), |t| t.font_bold());
                            push_branch_field(ui, &mut row.destination, branches);
                            ui.row().w(48).center().children(|ui| {
                                ui.checkbox(&mut row.track, "")
                                    .aria_label(format_args!("跟踪 {}", local.name))
                                    .tooltip("推送后设置此上游，未选中时保留现有配置");
                            });
                        });
                });
            rule(ui);
            ui.row().w_fill().px(12).h(30).gap(10).children(|ui| {
                let count = form.rows.iter().filter(|r| r.selected).count();
                let mut all = count > 0 && count == form.rows.len();
                if ui.checkbox(&mut all, "选中所有").changed() {
                    for row in &mut form.rows {
                        row.selected = all;
                    }
                }
                ui.text(format_args!("已选 {count} / {} 个分支", form.rows.len()))
                    .muted();
            });
        });
}

fn push_action(form: &Form, repo: &Repo, remote: &git::RemoteUrl) -> git::Result<Action> {
    let mut branches = Vec::new();
    let mut targets = std::collections::HashSet::new();
    for row in form.rows.iter().filter(|row| row.selected) {
        let target = row.destination.trim();
        if target.is_empty() || !targets.insert(target) {
            return Err("请为所选分支指定互不重复的远程分支。".into());
        }
        let lease = if form.force {
            let key = format!("refs/remotes/{}/{target}", remote.name);
            Some(
                repo.refs
                    .iter()
                    .find(|r| r.key == key)
                    .ok_or("强制推送前请先获取目标分支。")?
                    .oid
                    .clone(),
            )
        } else {
            None
        };
        branches.push(PushBranch {
            local: row.local.clone(),
            destination: target.into(),
            track: row.track,
            lease,
        });
    }
    Ok(Action::Push {
        remote: remote.clone(),
        branches,
        tags: form.tags,
    })
}

pub(super) fn show(ui: &mut Ui<'_>, s: &mut State) {
    let palette = colors(ui);
    let locked = s.locked();
    if !ui.is_dialog_open("network") {
        s.forms.network = None;
        return;
    }
    let form = match &mut s.forms.network {
        Some(Dialog::Transfer(form)) => form,
        Some(Dialog::Compare(view)) => {
            view.show(ui, s.editor.hide_numbers);
            return;
        }
        Some(Dialog::Delete(remote, target)) => {
            let mut job = None;
            ui.dialog("network").title("删除远程分支").children(|ui| {
                ui.text(&target.name).font_semibold().selectable().w_fill();
                ui.text(&remote.fetch).muted().selectable().w_fill();
                ui.text(format_args!("预期提交  {}", git::short(&target.oid))).w_fill();
                ui.text("将删除远端分支，其他协作者也会受到影响。本地分支会保留。远端版本变化时停止删除。")
                    .text_color(palette.red).w_fill();
                if buttons(ui, "network", "确认删除", locked) {
                    job = Some(Job::Write(Action::DeleteRemote {
                        remote: remote.clone(),
                        target: target.clone(),
                    }));
                }
            });
            if let Some(job) = job {
                s.request(job);
            }
            return;
        }
        None => return,
    };
    let repo = &s.repo;
    let (title, width) = match form.kind {
        Network::Push => (format!("推送  ·  {}", repo.name()), 810.),
        Network::Pull => ("拉取".into(), 700.),
        Network::Fetch => ("获取".into(), 600.),
    };
    let mut job = None;
    panel(ui, "network", &title, width, |ui| {
        if repo.urls.is_empty() {
            ui.text("当前仓库还没有远程地址。请先添加一个远程仓库。")
                .w_fill();
            ui.row().w_fill().justify_end().gap(7).children(|ui| {
                if actions(ui, "network", "仓库设置", locked) {
                    ui.close_dialog("network");
                    job = Some(Job::Repository);
                }
            });
            return;
        }
        let choices: Vec<_> = repo
            .remotes
            .iter()
            .map(|r| (r.clone(), r.as_str()))
            .collect();
        ui.row().w_fill().gap(7).children(|ui| {
            let pull = form.kind == Network::Pull;
            label(
                ui,
                match form.kind {
                    Network::Pull => "从远端拉取",
                    Network::Push => "推送到仓库",
                    _ => "远程仓库",
                },
                if pull { 123 } else { 82 },
            );
            let selector = ui.select(&mut form.remote, &choices);
            if (if pull {
                selector.w_fill()
            } else {
                selector.w(136)
            })
            .changed()
            {
                form.select_remote(repo);
            }
            if !pull {
                address(ui, form, repo);
            }
        });
        let Some(remote) = repo.urls.iter().find(|r| r.name == form.remote) else {
            ui.text("请选择有效的远程仓库。").text_color(palette.red);
            return;
        };
        let prefix = format!("{}/", form.remote);
        let branches: Vec<_> = repo
            .refs
            .iter()
            .filter(|r| r.group == 2)
            .filter_map(|r| r.name.strip_prefix(&prefix))
            .collect();
        match form.kind {
            Network::Pull => {
                ui.row()
                    .w_fill()
                    .pl(130)
                    .children(|ui| address(ui, form, repo));
                if pull(ui, form, repo, &branches) && !locked {
                    job = Some(Job::Write(Action::Remote {
                        kind: Network::Fetch,
                        remote: form.remote.clone(),
                        branch: String::new(),
                    }));
                }
            }
            Network::Push => push(ui, form, repo, &branches),
            Network::Fetch => {
                ui.text("更新远程跟踪分支，保留当前工作区。").muted();
            }
        }
        let mut blocked = locked;
        let mut error = None;
        ui.row().w_fill().gap(8).children(|ui| {
            if form.kind == Network::Push {
                let any = form.rows.iter().any(|r| r.selected);
                ui.checkbox(&mut form.tags, "推送所有标签");
                if !any {
                    form.force = false;
                }
                ui.checkbox(&mut form.force, "强制推送").disabled(!any);
                if form.force {
                    ui.text("远端版本变化时停止").text_color(palette.red);
                }
                blocked |= (!any && !form.tags) || repo.current().rebasing;
            } else if form.kind == Network::Pull {
                blocked |= repo.status.merge_blocker(form.options.mode).is_some()
                    || !branches.contains(&form.destination.as_str());
            }
            ui.spacer();
            if actions(ui, "network", form.kind.label(), blocked) {
                let action = match form.kind {
                    Network::Fetch => Action::Remote {
                        kind: Network::Fetch,
                        remote: form.remote.clone(),
                        branch: String::new(),
                    },
                    Network::Pull => Action::Pull {
                        remote: remote.clone(),
                        branch: form.destination.clone(),
                        options: form.options,
                    },
                    Network::Push => match push_action(form, repo, remote) {
                        Ok(action) if form.force => {
                            form.pending = Some(action);
                            ui.open_dialog("confirm-force");
                            return;
                        }
                        Ok(action) => action,
                        Err(err) => {
                            error = Some(err);
                            return;
                        }
                    },
                };
                ui.close_dialog("network");
                job = Some(Job::Write(action));
            }
        });
        if let Some(err) = error {
            ui.toast(err).danger();
        }
    });
    ui.dialog("confirm-force")
        .title("确认强制推送")
        .children(|ui| {
            if let Some(Action::Push { branches, .. }) = &form.pending {
                ui.text("这可能覆盖他人的提交。仅当远端仍是以下版本时才会更新。")
                    .text_color(palette.red)
                    .w_fill();
                for b in branches {
                    ui.text(format_args!(
                        "{} → {}/{}  ·  {}",
                        b.local.name,
                        form.remote,
                        b.destination,
                        git::short(b.lease.as_deref().unwrap_or_default())
                    ))
                    .w_fill();
                }
                if buttons(ui, "confirm-force", "确认强制推送", locked) {
                    ui.close_dialog("network");
                    job = form.pending.take().map(Job::Write);
                }
            }
        });
    if let Some(job) = job {
        s.request(job);
    }
}

fn address(ui: &mut Ui<'_>, form: &Form, repo: &Repo) {
    let palette = colors(ui);
    if let Some(remote) = repo.urls.iter().find(|r| r.name == form.remote) {
        let address = if form.kind == Network::Push {
            &remote.push
        } else {
            &remote.fetch
        };
        ui.row()
            .h(26)
            .w_fill()
            .px(7)
            .border(1, palette.line)
            .bg(palette.background)
            .children(|ui| {
                ui.text(address).w_fill().truncate().muted().selectable();
            });
    }
}
