use super::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Keep,
    Work,
    Branch,
    New,
}
pub enum Job {
    Publish(git::Head, Action, Option<String>),
    Load(PathBuf, Scope, Focus),
    Clone(String, PathBuf),
    Inspect(File),
    Write(Action),
    Files(Source),
    Diff(Source, File),
}
impl Job {
    fn label(&self) -> &'static str {
        match self {
            Self::Publish(..) => "推送本次提交",
            Self::Load(_, _, Focus::New) => "打开仓库",
            Self::Load(_, _, Focus::Branch) => "读取历史",
            Self::Load(..) => "刷新仓库",
            Self::Clone(..) => "克隆仓库",
            Self::Inspect(_) => "核对文件版本",
            Self::Write(a) => a.label(),
            Self::Files(_) => "读取文件",
            Self::Diff(..) => "读取差异",
        }
    }
    // Selection previews are interruptible, including the first click of a branch double-click.
    fn loading(&self) -> bool {
        matches!(
            self,
            Self::Load(_, _, Focus::New | Focus::Keep | Focus::Work)
                | Self::Inspect(_)
                | Self::Clone(..)
        )
    }
    fn writing(&self) -> bool {
        matches!(self, Self::Write(_) | Self::Publish(..) | Self::Clone(..))
    }
}
enum Outcome {
    Committed(git::Result<git::Status>),
    Published(Option<String>),
    Loaded(Box<Repo>, Focus),
    Confirm(git::DiscardPlan),
    Changed(Action),
    Files(Vec<File>),
    Diff(Patch),
}
struct Running {
    label: &'static str,
    show_at: Duration,
    obsolete: bool,
    write: bool,
    load: bool,
    remote: bool,
    cancel: Arc<AtomicBool>,
    receive: mpsc::Receiver<git::Result<Outcome>>,
}

pub struct State {
    pub editor: composer::Editor,
    pub close_tab: bool,
    pub forms: dialogs::Forms,
    pub repo: Repo,
    pub commit: Option<usize>,
    pub files: Vec<File>,
    pub selected: Option<(Source, usize)>,
    history_path: Option<String>,
    pub patch: Patch,
    pub files_only: bool,
    pub query: String,
    pub filter: String,
    pub matches: Vec<usize>,
    pub jump: bool,
    pub open: [bool; 4],
    pub draft: String,
    pub branch: String,
    pub create: bool,
    pub remote: String,
    pub destination: String,
    pub network: Network,
    pub input: String,
    pub error: String,
    pub notice: String,
    pub active: bool,
    pub picking_folder: bool,
    queue: Option<Job>,
    running: Option<Running>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            editor: composer::Editor::default(),
            close_tab: false,
            forms: dialogs::Forms::default(),
            repo: Repo::default(),
            commit: None,
            files: Vec::new(),
            selected: None,
            history_path: None,
            patch: Patch::default(),
            files_only: false,
            query: String::new(),
            filter: String::new(),
            matches: Vec::new(),
            jump: false,
            open: [true, true, true, false],
            draft: String::new(),
            branch: String::new(),
            create: false,
            remote: String::new(),
            destination: String::new(),
            network: Network::Fetch,
            input: String::new(),
            error: String::new(),
            notice: String::new(),
            active: false,
            picking_folder: false,
            queue: None,
            running: None,
        }
    }
}

impl State {
    pub fn ready(&self) -> bool {
        !self.repo.root.as_os_str().is_empty()
    }
    pub fn busy(&self) -> bool {
        self.queue.is_some() || self.running.is_some()
    }
    pub fn locked(&self) -> bool {
        self.queue
            .as_ref()
            .is_some_and(|job| job.writing() || job.loading())
            || self.running.as_ref().is_some_and(|r| r.write || r.load)
    }
    pub fn writing(&self) -> bool {
        self.queue.as_ref().is_some_and(Job::writing)
            || self.running.as_ref().is_some_and(|r| r.write)
    }
    pub fn busy_label(&self) -> Option<&'static str> {
        self.queue.as_ref().map(Job::label).or_else(|| {
            self.running.as_ref().map(|r| {
                if r.cancel.load(Ordering::Relaxed) {
                    "停止操作"
                } else {
                    r.label
                }
            })
        })
    }
    pub fn wait_label(&self, ui: &mut Ui<'_>) -> Option<&'static str> {
        if !self.locked() {
            return None;
        }
        if self.queue.is_none()
            && let Some(r) = &self.running
            && let Some(delay) = r.show_at.checked_sub(ui.elapsed())
            && !delay.is_zero()
        {
            ui.request_repaint_after(delay);
            return None;
        }
        self.busy_label()
    }
    pub fn network_running(&self) -> bool {
        self.running.as_ref().is_some_and(|r| r.remote)
    }
    pub fn stopping(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|r| r.cancel.load(Ordering::Relaxed))
    }
    pub fn stop(&self) {
        if let Some(task) = &self.running
            && task.remote
        {
            task.cancel.store(true, Ordering::Relaxed);
        }
    }
    pub fn request(&mut self, job: Job) {
        if self.locked() {
            return;
        }
        self.queue = Some(job);
    }
    pub fn open_path(&mut self, path: PathBuf) {
        if !path.as_os_str().is_empty() {
            self.request(Job::Load(path, Scope::default(), Focus::New));
        }
    }
    pub fn refresh(&mut self) {
        if self.ready() {
            self.request(Job::Load(
                self.repo.root.clone(),
                self.repo.scope.clone(),
                Focus::Keep,
            ));
        }
    }
    pub fn scope(&mut self, scope: Scope, focus: Focus) {
        self.request(Job::Load(self.repo.root.clone(), scope, focus));
    }
    pub fn scope_ref(&mut self, key: Option<String>) {
        self.scope(
            Scope {
                reference: key,
                remote: self.repo.scope.remote,
                count: git::PAGE,
            },
            Focus::Branch,
        );
    }
    pub fn selected_file(&self) -> Option<&File> {
        self.selected
            .as_ref()
            .and_then(|(source, i)| self.list(source).get(*i))
    }
    pub fn list(&self, source: &Source) -> &[File] {
        match source {
            Source::Index => &self.repo.status.staged,
            Source::Work => &self.repo.status.work,
            Source::History { .. } => &self.files,
        }
    }
    pub fn history_source(&self) -> Option<Source> {
        let c = self.repo.log.get(self.commit?)?;
        Some(Source::History {
            oid: c.oid.clone(),
            parent: c.parents.first().cloned(),
        })
    }
    pub fn choose(&mut self, src: Source, index: usize) {
        if self.locked() {
            return;
        }
        if let Some(f) = self.list(&src).get(index).cloned() {
            self.editor.marked.clear();
            self.editor.anchor = index;
            self.selected = Some((src.clone(), index));
            self.patch = Patch::note("读取差异…");
            self.request(Job::Diff(src, f));
        }
    }
    pub fn select(&mut self, commit: Option<usize>) {
        self.select_with_path(commit, None);
    }
    fn select_with_path(&mut self, commit: Option<usize>, previous: Option<(Source, String)>) {
        if self.locked() {
            return;
        }
        // A clean worktree needs no follow-up request. Invalidate any pending
        // response even when there won't be a new job to replace it.
        self.queue = None;
        if let Some(running) = &mut self.running {
            running.obsolete = true;
        }
        self.commit = commit;
        self.selected = None;
        self.files.clear();
        self.patch = Patch::default();
        if let Some(src) = self.history_source() {
            self.history_path = previous.and_then(|(old, path)| (old == src).then_some(path));
            self.request(Job::Files(src));
        } else {
            if let Some((old, name)) = previous {
                let mut sources = [Source::Work, Source::Index];
                if old == Source::Index {
                    sources.reverse();
                }
                for source in sources {
                    if let Some(i) = self.list(&source).iter().position(|f| f.path == name) {
                        self.choose(source, i);
                        return;
                    }
                }
            }
            if !self.repo.status.work.is_empty() {
                self.choose(Source::Work, 0);
            } else if !self.repo.status.staged.is_empty() {
                self.choose(Source::Index, 0);
            }
        }
    }
    pub fn reindex(&mut self) {
        self.filter = self.query.trim().to_lowercase();
        self.matches = self
            .repo
            .log
            .iter()
            .enumerate()
            .filter(|(_, c)| c.search.contains(&self.filter))
            .map(|(i, _)| i)
            .collect();
    }
    pub fn install(&mut self, repo: Repo, focus: Focus) {
        self.editor.marked.clear();
        if self.repo.current() != repo.current() || self.repo.push_target() != repo.push_target() {
            self.editor.reset_options();
        }
        let old = self
            .commit
            .and_then(|i| self.repo.log.get(i))
            .map(|c| c.oid.clone());
        let last = self
            .selected
            .as_ref()
            .zip(self.selected_file())
            .map(|((src, _), f)| (src.clone(), f.path.clone()));
        if focus == Focus::New {
            if self.repo.root != repo.root {
                self.draft.clear();
            }
            self.files_only = false;
        }
        self.repo = repo;
        if focus != Focus::Keep {
            self.query.clear();
            self.jump = true;
        }
        self.reindex();
        match focus {
            Focus::Keep => {
                let id = old.and_then(|id| self.repo.log.iter().position(|c| c.oid == id));
                self.select_with_path(id, last);
            }
            Focus::Branch => {
                self.files_only = false;
                let row = self
                    .repo
                    .target()
                    .and_then(|r| self.repo.log.iter().position(|c| c.oid == r.oid));
                self.select(row);
            }
            Focus::Work => self.select_with_path(None, last),
            Focus::New => self.select(None),
        }
    }
    pub fn poll(&mut self, ui: &mut Ui<'_>, tabs: &mut Tabs) {
        let Some(running) = &self.running else {
            return;
        };
        let result = match running.receive.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("后台任务意外退出".into()),
        };
        let write = running.write;
        let cloned = running.write && running.load;
        let obsolete = running.obsolete;
        self.running = None;
        // A newer selection supersedes both file and patch responses.
        if obsolete || self.queue.is_some() {
            return;
        }
        match result {
            Ok(Outcome::Committed(status)) => {
                let pr = self
                    .editor
                    .pull_request
                    .then(|| self.repo.comparison.clone())
                    .flatten();
                self.draft.clear();
                self.editor.reset_options();
                if let Ok(status) = status
                    && status.head.branch == self.repo.current().branch
                    && status.upstream == self.repo.status.upstream
                    && let Some((remote, branch)) = self.repo.push_target()
                {
                    self.request(Job::Publish(
                        status.head,
                        Action::Remote {
                            kind: Network::Push,
                            remote: remote.into(),
                            branch: branch.into(),
                        },
                        pr,
                    ));
                } else {
                    self.error = "本地提交已完成，无法确认分支或上游状态，已停止推送。".into();
                    ui.open_dialog("error");
                    self.refresh();
                }
            }
            Ok(Outcome::Published(link)) => {
                self.notice = "已提交并推送".into();
                if let Some(link) = link {
                    composer::open_comparison(ui, &link);
                }
                self.scope(self.repo.scope.clone(), Focus::Work);
            }
            Ok(Outcome::Loaded(repo, Focus::New)) => {
                tabs.open(self, *repo);
                if cloned {
                    ui.toast("克隆成功").success();
                }
            }
            Ok(Outcome::Confirm(plan)) => {
                self.forms.discard = Some(plan);
                ui.open_dialog("discard");
            }
            Ok(Outcome::Loaded(repo, focus)) => {
                tabs.library.update(&repo);
                self.install(*repo, focus);
                if !self.notice.is_empty() {
                    ui.toast(std::mem::take(&mut self.notice)).success();
                }
            }
            Ok(Outcome::Files(files)) => {
                self.files = files;
                if !self.files.is_empty()
                    && let Some(src) = self.history_source()
                {
                    let index = self
                        .history_path
                        .take()
                        .and_then(|p| self.files.iter().position(|f| f.path == p))
                        .unwrap_or(0);
                    self.choose(src, index);
                }
            }
            Ok(Outcome::Diff(patch)) => self.patch = patch,
            Ok(Outcome::Changed(action)) => {
                match action {
                    Action::Commit { .. } => {
                        self.draft.clear();
                        self.editor.reset_options();
                    }
                    Action::Stash { .. } => self.forms.stash_message.clear(),
                    _ => {}
                }
                self.notice = format!("{}成功", action.label());
                let scope = if matches!(
                    action,
                    Action::Switch { .. }
                        | Action::Checkout(_)
                        | Action::BranchAt { .. }
                        | Action::Merge { .. }
                        | Action::AbortMerge
                ) {
                    Scope::default()
                } else {
                    self.repo.scope.clone()
                };
                self.scope(scope, Focus::Work);
            }
            Err(err) => {
                if self.selected.is_some() && self.patch.note == "读取差异…" {
                    self.patch = Patch::note("无法读取差异，请刷新重试。");
                }
                self.error = if self.notice.is_empty() {
                    err
                } else {
                    format!("{}，但刷新失败。\n{err}", std::mem::take(&mut self.notice))
                };
                ui.open_dialog("error");
                if write && !cloned && self.ready() {
                    self.scope(self.repo.scope.clone(), Focus::Work);
                }
            }
        }
    }
    pub fn dispatch(&mut self, ui: &mut Ui<'_>) {
        if self.running.is_some() {
            return;
        }
        let Some(job) = self.queue.take() else {
            return;
        };
        let (send, receive) = mpsc::channel();
        // Suppress flashes on quick refocus refreshes. Writes and their follow-up
        // refreshes share a continuous indicator, even on fast repositories.
        let show_at = match job {
            Job::Load(_, _, Focus::Keep) => ui.elapsed() + Duration::from_millis(150),
            _ => ui.elapsed(),
        };
        let path = if let Job::Load(path, ..) = &job {
            path.clone()
        } else {
            self.repo.root.clone()
        };
        let git = Git::new(path);
        self.running = Some(Running {
            label: job.label(),
            show_at,
            obsolete: false,
            receive,
            cancel: git.cancel.clone(),
            load: job.loading(),
            write: job.writing(),
            remote: matches!(
                job,
                Job::Write(Action::Remote { .. }) | Job::Publish(..) | Job::Clone(..)
            ),
        });
        let head = self.repo.current().clone();
        let push = self.editor.push && self.repo.push_target().is_some();
        let wake = ui.waker();
        thread::spawn(move || {
            let result = match job {
                Job::Publish(committed, action, link) => git
                    .execute(&committed, &action)
                    .map(|()| Outcome::Published(link))
                    .map_err(|e| format!("本地提交已成功，但推送未完成。无需重复提交。\n{e}")),
                Job::Clone(url, path) => git
                    .clone_into(&url, &path)
                    .map(|r| Outcome::Loaded(Box::new(r), Focus::New)),
                Job::Inspect(f) => git.prepare_discard(&f).map(Outcome::Confirm),
                Job::Load(_, scope, focus) => {
                    git.load(scope).map(|r| Outcome::Loaded(Box::new(r), focus))
                }
                Job::Write(a) => git.execute(&head, &a).map(|()| {
                    if push && matches!(a, Action::Commit { .. }) {
                        Outcome::Committed(git.status())
                    } else {
                        Outcome::Changed(a)
                    }
                }),
                Job::Files(Source::History { oid, parent }) => {
                    git.files(&oid, parent.as_deref()).map(Outcome::Files)
                }
                Job::Files(_) => unreachable!(),
                Job::Diff(source, file) => git.patch(&source, &file).map(Outcome::Diff),
            };
            let _ = send.send(result);
            wake.wake();
        });
    }
}
