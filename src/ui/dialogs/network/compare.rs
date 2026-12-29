use super::*;
use std::sync::{atomic::Ordering, mpsc};

struct Preview {
    files: Option<Vec<File>>,
    patch: Patch,
}

// The dialog owns its own receiver so it never replaces a history or worktree preview.
struct Task {
    git: Git,
    receive: mpsc::Receiver<git::Result<Preview>>,
}

impl Drop for Task {
    fn drop(&mut self) {
        self.git.cancel.store(true, Ordering::Relaxed);
    }
}

pub struct Comparison {
    root: PathBuf,
    settings: Arc<Settings>,
    head: git::Head,
    target: git::Reference,
    task: Option<Task>,
    files: Vec<File>,
    selected: usize,
    patch: Patch,
}

impl Comparison {
    pub(super) fn new(
        ui: &Ui<'_>,
        repo: &Repo,
        target: &git::Reference,
        settings: &Arc<Settings>,
    ) -> Self {
        let mut view = Self {
            root: repo.root.clone(),
            settings: settings.clone(),
            head: repo.current().clone(),
            target: target.clone(),
            task: None,
            files: Vec::new(),
            selected: 0,
            patch: Patch::default(),
        };
        if view.head.oid.is_empty() {
            view.patch = Patch::note("当前 HEAD 尚无提交，无法对比。");
        } else {
            view.load(ui, None);
        }
        view
    }

    pub(super) fn busy(&self) -> bool {
        self.task.is_some()
    }

    fn load(&mut self, ui: &Ui<'_>, file: Option<File>) {
        let mut git = Git::configured(self.root.clone(), self.settings.clone());
        git.local_only = true;
        let head = self.head.clone();
        let target = self.target.clone();
        let (send, receive) = mpsc::channel();
        self.task = Some(Task {
            git: git.clone(),
            receive,
        });
        self.patch = Patch::note("读取差异…");
        let wake = ui.waker();
        std::thread::spawn(move || {
            let read = || {
                let files = file
                    .is_none()
                    .then(|| git.files(&target.oid, Some(&head.oid)))
                    .transpose()?;
                let source = Source::History {
                    oid: target.oid.clone(),
                    parent: Some(head.oid.clone()),
                };
                let patch = match file.as_ref().or_else(|| files.as_ref()?.first()) {
                    Some(f) => git.patch(&source, f).unwrap_or_else(|e| Patch::note(&e)),
                    None => Patch::note("两个提交之间没有文件差异。"),
                };
                git.check_comparison(&head, &target)?;
                Ok(Preview { files, patch })
            };
            if send.send(read()).is_ok() {
                wake.wake();
            }
        });
    }

    fn poll(&mut self) {
        let Some(task) = &self.task else { return };
        match task.receive.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Ok(Ok(preview)) => {
                if let Some(files) = preview.files {
                    self.files = files;
                }
                self.patch = preview.patch;
            }
            result => {
                self.files.clear();
                self.patch = match result {
                    Ok(Err(err)) => Patch::note(&err),
                    _ => Patch::note("后台读取已停止，请重试。"),
                };
            }
        }
        self.task = None;
    }

    pub(super) fn show(&mut self, ui: &mut Ui<'_>, editor: &mut composer::Editor) {
        let palette = colors(ui);
        self.poll();
        let (width, height) = ui.window_size();
        panel(ui, "network", "与当前对比", width.min(1200.), |ui| {
            ui.text(format_args!(
                "HEAD · {} ({})  →  {} ({})",
                self.head.label(),
                git::short(&self.head.oid),
                self.target.name,
                git::short(&self.target.oid)
            ))
            .w_fill()
            .font_semibold()
            .selectable();
            ui.row()
                .w_fill()
                .h((height - 290.).clamp(140., 640.))
                .bg(palette.background)
                .border(1, palette.edge)
                .gap(0)
                .children(|ui| {
                    if self.files.is_empty() {
                        center(ui, &self.patch.note);
                        return;
                    }
                    ui.column()
                        .w((width * 0.28).min(340.))
                        .h_fill()
                        .children(|ui| {
                            ui.list(self.files.len())
                                .row_height(26)
                                .fill()
                                .show(|ui, i| {
                                    let file = &self.files[i];
                                    let (_, row) = ui
                                        .row()
                                        .fill()
                                        .gap(6)
                                        .px(7)
                                        .bg(if i == self.selected {
                                            palette.hover
                                        } else {
                                            palette.background
                                        })
                                        .hover(|r| r.bg(palette.hover))
                                        .children_with_response(|ui| {
                                            changes::badge(ui, file.code);
                                            ui.text(file.label()).w_fill().truncate();
                                        });
                                    if row.clicked() && self.selected != i {
                                        self.selected = i;
                                        self.load(ui, Some(file.clone()));
                                    }
                                });
                        });
                    ui.column().w(1).h_fill().bg(palette.line).children(|_| {});
                    ui.column().fill().gap(0).children(|ui| {
                        let file = &self.files[self.selected];
                        ui.row()
                            .w_fill()
                            .h(26)
                            .px(7)
                            .gap(8)
                            .bg(palette.panel)
                            .children(|ui| {
                                ui.text(file.label()).w_fill().truncate().selectable();
                                ui.text(format_args!("+{}", self.patch.adds))
                                    .text_color(palette.teal);
                                ui.text(format_args!("−{}", self.patch.dels))
                                    .text_color(palette.red);
                                editor.diff_mode.toggle(ui);
                            });
                        if self.patch.note.is_empty() {
                            changes::patch_view(
                                ui,
                                (&self.target.oid, &file.path),
                                file,
                                &self.patch,
                                editor,
                                None,
                                None,
                            );
                        } else {
                            center(ui, &self.patch.note);
                        }
                    });
                });
            ui.row().w_fill().gap(7).children(|ui| {
                ui.text("只对比本地已有的提交，不包含暂存区或工作区改动。")
                    .muted();
                ui.spacer();
                if ui.button("关闭").outline().w(74).clicked() {
                    ui.close_dialog("network");
                }
            });
        });
    }
}
