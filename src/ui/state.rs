use super::*;
use changes::conflict::Editor as ConflictEditor;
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
    Restore,
}
pub enum Leave {
    Choose(Source, usize),
    Select(Option<usize>),
    Search,
    Job(Box<Job>),
    Tab(usize),
    Workspace(usize),
    Close,
    Exit,
}
pub enum Job {
    External(external::Open, PathBuf),
    Restore(PathBuf, Option<PathBuf>),
    Publish(git::Head, Action, Option<String>),
    Load(PathBuf, Scope, Focus),
    OpenWorktree(PathBuf),
    Refresh(Box<git::HistoryQuery>, Focus, Option<Box<git::Status>>),
    Tab(Box<tabs::TabLoad>),
    History(Box<git::HistoryQuery>, Focus),
    Search(git::Search, usize),
    Clone(String, PathBuf),
    Inspect(File),
    InspectWorktree(git::Worktree),
    InspectConflict(Arc<git::Status>, String, git::ConflictOp),
    SaveConflict(Box<git::ConflictPreview>, bool),
    InspectBatch(Arc<git::Status>, Vec<File>, bool),
    DiscardDiff(File),
    Repository,
    Write(Action),
    ApplyPull(git::FetchedPull),
    Files(Source),
    Diff(Source, File),
}
impl Job {
    fn load_focus(&self) -> Option<Focus> {
        match self {
            Self::Load(_, _, focus) => Some(*focus),
            Self::Restore(_, Some(_)) | Self::OpenWorktree(_) => Some(Focus::New),
            _ => None,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::External(..) => "打开外部工具",
            Self::OpenWorktree(_) => "打开工作树",
            Self::InspectWorktree(_) => "检查工作树",
            Self::Restore(..) | Self::Load(_, _, Focus::Restore) => "恢复仓库标签",
            Self::Tab(..) => "切换仓库",
            Self::Publish(..) => "推送本次提交",
            Self::Load(_, _, Focus::New) => "打开仓库",
            Self::History(..) | Self::Load(_, _, Focus::Branch) => "读取历史",
            Self::Search(..) => "搜索提交",
            Self::Load(..) | Self::Refresh(..) => "刷新仓库",
            Self::Clone(..) => "克隆仓库",
            Self::Inspect(_) | Self::InspectConflict(..) | Self::InspectBatch(..) => "核对文件版本",
            Self::DiscardDiff(_) => "读取差异",
            Self::SaveConflict(_, true) => "解决冲突并暂存",
            Self::SaveConflict(_, false) => "保存冲突文件",
            Self::Repository => "读取仓库设置",
            Self::Write(
                Action::Pull { .. }
                | Action::Remote {
                    kind: Network::Pull,
                    ..
                },
            ) => "下载远程更新",
            Self::ApplyPull(pull) => pull.label(),
            Self::Write(a) => a.label(),
            Self::Files(_) => "读取文件",
            Self::Diff(..) => "读取差异",
        }
    }
    // Selection previews are interruptible, including the first click of a branch double-click.
    fn loading(&self) -> bool {
        matches!(
            self,
            Self::External(..)
                | Self::OpenWorktree(_)
                | Self::InspectWorktree(_)
                | Self::Restore(..)
                | Self::Tab(..)
                | Self::Load(
                    _,
                    _,
                    Focus::New | Focus::Keep | Focus::Work | Focus::Restore
                )
                | Self::History(_, Focus::Keep)
                | Self::Refresh(..)
                | Self::Inspect(_)
                | Self::InspectConflict(..)
                | Self::InspectBatch(..)
                | Self::Repository
                | Self::Clone(..)
        )
    }
    fn writing(&self) -> bool {
        matches!(
            self,
            Self::Write(_)
                | Self::ApplyPull(_)
                | Self::Publish(..)
                | Self::Clone(..)
                | Self::SaveConflict(..)
        )
    }
}
enum Outcome {
    ToolStarted,
    Tabs(tabs::Workspaces, Option<git::Result<Box<Repo>>>),
    Tab(Box<tabs::TabResult>),
    Unavailable,
    Committed(git::Result<git::Status>),
    Published(Option<String>),
    Loaded(Box<Repo>, Focus),
    ReuseHistory(Box<Repo>, Focus),
    History(Box<git::HistoryPage>, Focus),
    Search(git::SearchPage, usize),
    Confirm(git::DiscardPlan),
    WorktreeRemoval(git::WorktreeRemoval),
    Conflict(Box<git::ConflictPlan>),
    Preview(git::Result<(Box<ConflictEditor>, Patch)>),
    Saved(Box<git::ConflictPreview>),
    Batch(Box<git::DiscardBatch>),
    DiscardDiff(Patch),
    Repository(Box<git::RepositoryConfig>),
    Fetched(git::FetchedPull),
    Pulled(Option<Box<git::Status>>),
    Changed(Action),
    LocalStatus(&'static str, Box<git::Status>),
    Files(Vec<File>, git::CommitDetails),
    Diff(Patch),
}
struct Running {
    label: &'static str,
    show_at: Duration,
    write: bool,
    load: bool,
    load_focus: Option<Focus>,
    tab: Option<PathBuf>,
    remote: bool,
    cancel: Arc<AtomicBool>,
    receive: mpsc::Receiver<git::Result<Outcome>>,
}

// A preload owns the same worker and response channel as a foreground tab
// switch. Clicking its tab transfers ownership without starting another Git.
pub(super) struct TabTask {
    pub root: PathBuf,
    running: Running,
}

impl TabTask {
    pub fn start(load: tabs::TabLoad, ui: &Ui<'_>, settings: Arc<Settings>) -> Self {
        let root = load.root.clone();
        let git = Git::configured(root.clone(), settings);
        let (send, receive) = mpsc::channel();
        let running = Running {
            label: "切换仓库",
            tab: Some(root.clone()),
            show_at: ui.elapsed(),
            receive,
            cancel: git.cancel.clone(),
            load: true,
            load_focus: None,
            write: false,
            remote: false,
        };
        let wake = ui.waker();
        thread::spawn(move || {
            let result = load.read(&git);
            let _ = send.send(Ok(Outcome::Tab(Box::new(result))));
            wake.wake();
        });
        Self { root, running }
    }
    pub fn poll(&self) -> Option<git::Result<tabs::TabResult>> {
        match self.running.receive.try_recv() {
            Ok(Ok(Outcome::Tab(result))) => Some(Ok(*result)),
            Err(mpsc::TryRecvError::Empty) => None,
            _ => Some(Err("后台预加载已停止".into())),
        }
    }
    pub fn cancel(&self) {
        self.running.cancel.store(true, Ordering::Relaxed);
    }
}

struct Resume {
    commit: Option<String>,
    file: Option<(Source, String)>,
    push_target: Option<(String, String)>,
}

pub struct State {
    pub settings: Arc<Settings>,
    pub next_fetch: Option<Duration>,
    resume: Option<Resume>,
    pub last_used: std::time::Instant,
    pub preload_bytes: usize,
    pub parked_bytes: usize,
    pub editor: composer::Editor,
    pub indices: [changes::FileIndex; 2],
    pub pending_views: Option<changes::PendingViews>,
    pub close_tab: bool,
    pub saving: bool,
    pub forms: dialogs::Forms,
    pub repo: Repo,
    pub commit: Option<usize>,
    pub files: Vec<File>,
    pub details: changes::Details,
    pub selected: Option<(Source, usize)>,
    history_path: Option<String>,
    pub patch: Patch,
    pub conflict: Option<Box<ConflictEditor>>,
    pub leave: Option<Leave>,
    pub files_only: bool,
    pub search: history::Search,
    pub filter: history::Filter,
    pub find: history::Find,
    pub history_rows: Vec<usize>,
    pub jump: bool,
    pub open: [bool; 6],
    pub selected_module: Option<String>,
    pub groups: [Vec<usize>; 4],
    pub ref_rows: [Vec<chrome::RefRow>; 4],
    pub folded_refs: std::collections::HashSet<String>,
    pub max_column: usize,
    pub draft: String,
    pub input: String,
    pub error: String,
    pub notice: String,
    pub picking_folder: bool,
    queue: Option<Job>,
    running: Option<Running>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            settings: Arc::default(),
            next_fetch: None,
            resume: None,
            last_used: std::time::Instant::now(),
            preload_bytes: 0,
            parked_bytes: 0,
            editor: composer::Editor::default(),
            indices: Default::default(),
            pending_views: None,
            close_tab: false,
            saving: false,
            forms: dialogs::Forms::default(),
            repo: Repo::default(),
            commit: None,
            files: Vec::new(),
            details: Default::default(),
            selected: None,
            history_path: None,
            patch: Patch::default(),
            conflict: None,
            leave: None,
            files_only: false,
            search: Default::default(),
            filter: Default::default(),
            find: Default::default(),
            history_rows: Vec::new(),
            jump: false,
            open: [true, true, true, false, true, true],
            selected_module: None,
            groups: Default::default(),
            ref_rows: Default::default(),
            folded_refs: Default::default(),
            max_column: 0,
            draft: String::new(),
            input: String::new(),
            error: String::new(),
            notice: String::new(),
            picking_folder: false,
            queue: None,
            running: None,
        }
    }
}

impl State {
    pub fn new(settings: Arc<Settings>) -> Self {
        let mut s = Self::default();
        s.repo.scope = settings.scope();
        s.editor.hide_numbers = !settings.line_numbers;
        s.editor.hide_spaces = !settings.show_spaces;
        s.draft.clone_from(&settings.template);
        s.settings = settings;
        s
    }
    pub fn has_draft(&self) -> bool {
        !self.draft.is_empty() && self.draft != self.settings.template
    }
    pub fn replace_tab(&mut self, mut tab: State) {
        tab.draft = std::mem::take(&mut self.draft);
        *self = tab;
    }
    pub fn apply_settings(&mut self, settings: Arc<Settings>) {
        if self.settings.template != settings.template
            && !self.editor.options.amend
            && !self.has_draft()
        {
            self.draft.clone_from(&settings.template);
        }
        if self.settings.line_numbers != settings.line_numbers {
            self.editor.hide_numbers = !settings.line_numbers;
        }
        if self.settings.show_spaces != settings.show_spaces {
            self.editor.hide_spaces = !settings.show_spaces;
        }
        if self.settings.fetch_minutes != settings.fetch_minutes {
            self.next_fetch = None;
        }
        if self.settings.page != settings.page || self.settings.git_path != settings.git_path {
            self.repo.cache_history = false;
        }
        if self.settings.page != settings.page {
            self.repo.scope.count = settings.page;
            if let Some(Job::Load(_, scope, Focus::Restore)) = &mut self.queue {
                scope.count = settings.page;
            }
        }
        if let Some(editor) = &mut self.conflict
            && !editor.preview.blocks.is_empty()
            && (self.settings.context != settings.context
                || self.settings.ignore_space != settings.ignore_space)
        {
            self.patch = editor.patch(&settings);
            editor.jump = true;
        }
        if self.conflict.is_none()
            && (self.settings.context != settings.context
                || self.settings.ignore_space != settings.ignore_space
                || self.settings.git_path != settings.git_path)
        {
            self.patch = Patch::note("读取差异…");
        }
        self.settings = settings;
    }
    pub fn restored_tab(root: PathBuf, settings: Arc<Settings>) -> Self {
        let mut tab = Self::new(settings);
        tab.repo.root = root.clone();
        tab.request(Job::Load(root, tab.settings.scope(), Focus::Restore));
        tab
    }
    pub fn prepare_restored(repo: Repo, git: &Git) -> Box<Self> {
        let mut tab = Box::new(Self::new(git.settings.clone()));
        tab.install(repo, Focus::Restore);
        tab.file_view(&Source::Work);
        tab.file_view(&Source::Index);
        if matches!(&tab.queue, Some(Job::Diff(_, f)) if f.code != 'U')
            && let Some(Job::Diff(source, file)) = tab.queue.take()
        {
            tab.patch = git
                .patch(&source, &file)
                .unwrap_or_else(|_| Patch::note("无法读取差异，请刷新重试。"));
        }
        tab
    }
    pub fn loading(&self, focus: Focus) -> bool {
        self.queue.as_ref().and_then(Job::load_focus) == Some(focus)
            || self.running.as_ref().and_then(|r| r.load_focus) == Some(focus)
    }
    pub fn restoring(&self) -> bool {
        self.loading(Focus::Restore)
    }
    pub fn tab_target(&self) -> Option<&PathBuf> {
        if let Some(Job::Tab(load)) = &self.queue {
            return Some(&load.root);
        }
        self.running.as_ref()?.tab.as_ref()
    }
    pub fn adopt_tab(&mut self, task: TabTask) {
        debug_assert!(!self.locked());
        self.cancel_preview();
        self.queue = None;
        self.running = Some(task.running);
    }
    pub fn cancel_tab(&mut self) {
        if self.tab_target().is_some() {
            self.queue = None;
            if let Some(task) = self.running.take() {
                task.cancel.store(true, Ordering::Relaxed);
            }
        }
    }
    pub fn suspended(&self) -> bool {
        self.resume.is_some()
    }
    pub fn ready(&self) -> bool {
        !self.repo.root.as_os_str().is_empty()
    }
    pub fn busy(&self) -> bool {
        self.saving || self.queue.is_some() || self.running.is_some() || self.forms.comparing()
    }
    pub fn locked(&self) -> bool {
        self.saving
            || self
                .queue
                .as_ref()
                .is_some_and(|job| job.writing() || job.loading())
            || self.running.as_ref().is_some_and(|r| r.write || r.load)
    }
    pub fn writing(&self) -> bool {
        self.saving
            || self.queue.as_ref().is_some_and(Job::writing)
            || self.running.as_ref().is_some_and(|r| r.write)
    }
    pub fn busy_label(&self) -> Option<&'static str> {
        if self.saving {
            return Some("保存设置");
        }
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
        if !self.locked() || self.tab_target().is_some() {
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
    pub(super) fn cancel_preview(&mut self) {
        // Dropping the receiver also excludes late results from the new selection.
        if self.running.as_ref().is_some_and(|r| !r.load && !r.write)
            && let Some(running) = self.running.take()
        {
            running.cancel.store(true, Ordering::Relaxed);
        }
    }
    pub fn request(&mut self, job: Job) {
        if self.locked() {
            return;
        }
        if self.conflict_dirty()
            && !matches!(
                job,
                Job::SaveConflict(..)
                    | Job::Repository
                    | Job::Inspect(_)
                    | Job::InspectWorktree(_)
                    | Job::InspectBatch(..)
                    | Job::DiscardDiff(_)
            )
        {
            self.leave = Some(Leave::Job(Box::new(job)));
            return;
        }
        self.cancel_preview();
        self.queue = Some(job);
    }
    pub fn open_path(&mut self, path: PathBuf) {
        if !path.as_os_str().is_empty() {
            self.request(Job::Load(path, self.settings.scope(), Focus::New));
        }
    }
    fn selection(&self) -> Resume {
        Resume {
            commit: self
                .commit
                .and_then(|i| self.log().get(i))
                .map(|c| c.oid.clone()),
            file: self
                .selected_path()
                .or_else(|| self.history_source().zip(self.history_path.clone())),
            push_target: self.repo.push_target().map(|(r, b)| (r.into(), b.into())),
        }
    }
    pub fn park(&mut self) {
        debug_assert!(!self.locked());
        self.cancel_preview();
        self.queue = None;
        if self.conflict.take().is_some() {
            self.patch = Patch::note("读取差异…");
        }
        self.editor.discard = None;
        self.forms.discard = None;
        self.last_used = std::time::Instant::now();
        // Don't keep large snapshots just to speed up a future tab change.
        let status = &self.repo.status;
        if self.repo.log.len() + self.search.page.log.len() > 2_000
            || self.repo.refs.len() > 4_096
            || status.work.len() + status.staged.len() + self.files.len() > 4_096
            || self.patch.lines.len() > 4_096
        {
            self.suspend();
        } else {
            self.parked_bytes = tabs::parked_bytes(self);
        }
    }
    pub fn suspend(&mut self) {
        debug_assert!(!self.locked());
        self.cancel_preview();
        self.queue = None;
        if self.resume.is_none() {
            self.resume = Some(self.selection());
        }
        self.selected = None;
        self.commit = None;
        self.history_path = None;
        self.parked_bytes = 0;
        self.files = Vec::new();
        self.details = Default::default();
        self.patch = Patch::default();
        self.search.page = Default::default();
        self.history_rows = Vec::new();
        self.find.hits = Vec::new();
        self.groups = Default::default();
        self.indices = Default::default();
        self.pending_views = None;
        self.editor.marked.clear();
        self.repo = Repo {
            root: std::mem::take(&mut self.repo.root),
            scope: std::mem::take(&mut self.repo.scope),
            status: git::Status {
                head: self.repo.status.head.clone(),
                behind: self.repo.status.behind,
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
    }
    pub fn reopen(&mut self, repo: Repo) {
        // A restored, previously inactive tab may still have its initial load queued.
        self.queue = None;
        self.install(repo, Focus::Keep);
    }
    pub fn finish_tab(&mut self, repo: Repo, preview: Option<(Source, File, Patch)>) {
        self.reopen(repo);
        if let Some((source, file, patch)) = preview
            && matches!(&self.queue, Some(Job::Diff(s, f)) if *s == source && *f == file)
        {
            self.queue = None;
            self.patch = patch;
        }
    }
    pub fn refresh(&mut self) {
        if self.ready() {
            self.reload(Focus::Keep, None);
        }
    }
    fn reload(&mut self, focus: Focus, status: Option<Box<git::Status>>) {
        if !self.repo.cache_history {
            self.request(Job::Load(
                self.repo.root.clone(),
                self.repo.scope.clone(),
                focus,
            ));
            return;
        }
        self.request(Job::Refresh(
            Box::new(self.repo.history_query(self.repo.scope.clone())),
            focus,
            status,
        ));
    }
    pub fn scope(&mut self, scope: Scope, focus: Focus) {
        if matches!(focus, Focus::Keep | Focus::Branch) {
            self.request(Job::History(
                Box::new(self.repo.history_query(scope)),
                focus,
            ));
            return;
        }
        if scope == self.repo.scope {
            self.reload(focus, None);
            return;
        }
        self.request(Job::Load(self.repo.root.clone(), scope, focus));
    }
    pub fn scope_ref(&mut self, key: Option<String>) {
        self.scope(
            Scope {
                reference: key,
                remote: self.repo.scope.remote,
                count: self.settings.page,
            },
            Focus::Branch,
        );
    }
    pub fn log(&self) -> &[git::Commit] {
        match self.search.open {
            true => &self.search.page.log,
            false => &self.repo.log,
        }
    }
    pub fn show_search(&mut self) {
        if self.conflict_dirty() {
            self.leave = Some(Leave::Search);
            return;
        }
        self.search.focus = true;
        if self.search.open {
            return;
        }
        self.search.previous = self.commit.map(|i| self.repo.log[i].oid.clone());
        self.files_only = false;
        self.search.open = true;
        self.reset_search(Duration::ZERO);
    }
    pub fn show_history(&mut self) {
        self.files_only = false;
        if !self.search.open {
            return;
        }
        self.search.close();
        let old = self.search.previous.take();
        self.select(old.and_then(|id| self.repo.log.iter().position(|c| c.oid == id)));
        self.jump = true;
    }
    pub fn show_files(&mut self) {
        self.files_only = true;
        if self.search.open || self.commit.is_some() {
            self.search.close();
            self.select(None);
        }
    }
    pub fn reset_search(&mut self, due: Duration) {
        self.search.page = Default::default();
        self.search.due = self.search.has_query().then_some(due);
        self.select(None);
        self.jump = true;
    }
    fn selected_path(&self) -> Option<(Source, String)> {
        self.selected
            .as_ref()
            .zip(self.selected_file())
            .map(|((src, _), f)| (src.clone(), f.path.clone()))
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
        let c = &self.log()[self.commit?];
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
            if self.conflict_dirty() {
                if self.selected.as_ref() != Some(&(src.clone(), index)) {
                    self.leave = Some(Leave::Choose(src, index));
                }
                return;
            }
            self.conflict = None;
            self.editor.marked.clear();
            self.editor.anchor = index;
            self.selected = Some((src.clone(), index));
            self.patch = Patch::note("读取差异…");
            self.request(Job::Diff(src, f));
        }
    }
    pub fn select(&mut self, commit: Option<usize>) {
        if self.conflict_dirty() {
            self.leave = Some(Leave::Select(commit));
            return;
        }
        self.select_with_path(commit, None);
    }
    fn select_with_path(&mut self, commit: Option<usize>, previous: Option<(Source, String)>) {
        if self.locked() {
            return;
        }
        // A clean worktree needs no follow-up request. Invalidate any pending
        // response even when there won't be a new job to replace it.
        self.queue = None;
        self.cancel_preview();
        self.commit = commit;
        self.conflict = None;
        self.selected = None;
        self.files = Vec::new();
        self.details = Default::default();
        self.patch = Patch::default();
        if let Some(src) = self.history_source() {
            self.history_path = previous.and_then(|(old, path)| (old == src).then_some(path));
            self.request(Job::Files(src));
            return;
        }
        if self.search.open {
            return;
        }
        if let Some((old, name)) = previous {
            let mut sources = [Source::Work, Source::Index];
            if old == Source::Index {
                sources.reverse();
            }
            for source in sources {
                let matches = self.editor.file_filter();
                if let Some(i) = self
                    .list(&source)
                    .iter()
                    .position(|f| f.path == name && matches(f))
                {
                    self.choose(source, i);
                    return;
                }
            }
        }
        let status = &self.repo.status;
        let filtered = !self.editor.search.trim().is_empty();
        if filtered && status.work.len() + status.staged.len() >= changes::ASYNC_FILES {
            // The background index will select the first match.
            return;
        }
        for source in [Source::Work, Source::Index] {
            let first = if filtered {
                self.file_view(&source).included.iter().position(|&v| v)
            } else {
                (!self.list(&source).is_empty()).then_some(0)
            };
            if let Some(i) = first {
                self.choose(source, i);
                return;
            }
        }
    }
    pub fn reindex(&mut self) {
        self.history_rows.clear();
        self.find.hits.clear();
        self.append_history(0);
    }
    fn append_history(&mut self, start: usize) {
        let first = self.history_rows.len();
        self.filter
            .append(&self.repo.log, start, &mut self.history_rows);
        self.find
            .append(&self.repo.log, &self.history_rows[first..]);
    }
    pub fn install(&mut self, repo: Repo, focus: Focus) {
        self.editor.marked.clear();
        let Resume {
            commit: old,
            file: last,
            push_target,
        } = self.resume.take().unwrap_or_else(|| self.selection());
        if self.repo.current() != repo.current()
            || push_target.as_ref().map(|(r, b)| (r.as_str(), b.as_str())) != repo.push_target()
        {
            self.editor.reset_options();
        }
        if matches!(focus, Focus::New | Focus::Restore) {
            if self.repo.root != repo.root {
                self.draft.clone_from(&self.settings.template);
            }
            self.files_only = false;
        }
        let refresh_search = self.search.open
            && (self.search.page.log.is_empty()
                || self.repo.current() != repo.current()
                || self.repo.refs != repo.refs);
        self.repo = repo;
        self.indices = Default::default();
        self.pending_views = None;
        self.groups = Default::default();
        if refresh_search && focus == Focus::Keep {
            self.reindex();
            self.reset_search(Duration::ZERO);
            return;
        }
        self.focus_history(focus, old, last);
    }
    fn focus_history(&mut self, focus: Focus, old: Option<String>, last: Option<(Source, String)>) {
        if focus != Focus::Keep {
            self.search.close();
            self.filter = Default::default();
            self.find = Default::default();
            self.jump = true;
        }
        self.max_column = self
            .repo
            .log
            .iter()
            .map(|c| c.graph.column)
            .max()
            .unwrap_or(0);
        self.reindex();
        match focus {
            Focus::Keep => {
                let id = old.and_then(|id| self.log().iter().position(|c| c.oid == id));
                // The file list and diff of the same commit and parent are
                // immutable. Keep them on screen across background refreshes.
                if let Some(i) = id
                    && let Some((Source::History { oid, parent }, _)) = &last
                    && self.selected.is_some()
                    && self.patch.note != "读取差异…"
                    && self.log()[i].oid == *oid
                    && self.log()[i].parents.first() == parent.as_ref()
                {
                    self.commit = Some(i);
                } else {
                    self.select_with_path(id, last);
                }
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
            Focus::New | Focus::Restore => self.select(None),
        }
    }
    pub fn poll(&mut self, ui: &mut Ui<'_>, tabs: &mut Tabs) {
        let Some(running) = &self.running else {
            return;
        };
        let result = match running.receive.try_recv() {
            Ok(Ok(Outcome::Fetched(_))) if running.cancel.load(Ordering::Relaxed) => {
                Err("已取消拉取，未更新本地分支。".into())
            }
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("后台任务意外退出".into()),
        };
        let write = running.write;
        let cloned = running.write && running.load;
        self.running = None;
        // A read for a modal can interrupt the workspace's first file preview.
        if matches!(
            result,
            Ok(Outcome::ToolStarted
                | Outcome::WorktreeRemoval(_)
                | Outcome::Repository(_)
                | Outcome::DiscardDiff(_)
                | Outcome::Conflict(_))
        ) && self.patch.note == "读取差异…"
            && let Some((source, index)) = self.selected.clone()
        {
            self.choose(source, index);
        }
        let reuse_history = matches!(result, Ok(Outcome::ReuseHistory(..)));
        match result {
            Ok(Outcome::ToolStarted) => {}
            Ok(Outcome::Tabs(groups, opened)) => {
                tabs.workspaces = groups;
                tabs.restore(self, opened, ui);
            }
            Ok(Outcome::Tab(result)) => tabs.loaded(self, *result, ui),
            Ok(Outcome::Unavailable) => {
                ui.toast(format_args!("无法恢复仓库「{}」，已跳过", self.repo.name()));
                tabs.skip_unavailable(self);
            }
            Ok(Outcome::Committed(status)) => {
                let pr = self
                    .editor
                    .pull_request
                    .then(|| self.repo.comparison.clone())
                    .flatten();
                self.draft.clone_from(&self.settings.template);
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
                self.reload(Focus::Work, None);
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
            Ok(Outcome::WorktreeRemoval(plan)) => {
                self.forms.removal = Some(plan);
                ui.open_dialog("remove-worktree");
            }
            Ok(Outcome::Conflict(plan)) => {
                self.forms.conflict = Some(plan);
                ui.open_dialog("conflict");
            }
            Ok(Outcome::Repository(config)) => {
                self.forms.repository = Some((*config).into());
                ui.open_dialog("repository");
            }
            Ok(Outcome::DiscardDiff(patch)) => {
                if let Some(batch) = &mut self.forms.batch {
                    batch.patch = patch;
                }
            }
            Ok(Outcome::Batch(plan)) => {
                if ui.is_dialog_open("discard-files")
                    && let Some(batch) = &mut self.forms.batch
                {
                    batch.plan = Some(plan);
                    ui.open_dialog("confirm-discard");
                }
            }
            Ok(Outcome::Loaded(mut repo, focus) | Outcome::ReuseHistory(mut repo, focus)) => {
                if focus == Focus::Restore || self.resume.is_some() {
                    tabs.library.remember(&repo);
                } else {
                    tabs.library.update(&repo);
                }
                if reuse_history {
                    self.resume = Some(self.selection());
                    repo.log = std::mem::take(&mut self.repo.log);
                    repo.layout = std::mem::take(&mut self.repo.layout);
                    repo.recent_messages = std::mem::take(&mut self.repo.recent_messages);
                    repo.more = self.repo.more;
                }
                self.install(*repo, focus);
                if !self.notice.is_empty() {
                    ui.toast(std::mem::take(&mut self.notice)).success();
                }
            }
            Ok(Outcome::History(page, focus)) => {
                let loaded = self.repo.log.len();
                let append = page.append;
                let old = self.commit.map(|i| self.log()[i].oid.clone());
                let last = self.selected_path();
                self.repo.apply_page(*page);
                if append {
                    self.max_column = self.max_column.max(
                        self.repo.log[loaded..]
                            .iter()
                            .map(|c| c.graph.column)
                            .max()
                            .unwrap_or(0),
                    );
                    self.append_history(loaded);
                    if self.patch.note == "读取差异…"
                        || (self.commit.is_some() && self.files.is_empty())
                    {
                        self.select_with_path(self.commit, last);
                    }
                } else {
                    self.focus_history(focus, old, last);
                }
            }
            Ok(Outcome::Search(page, skip)) => {
                self.search.page.log.extend(page.log);
                self.search.page.next = page.next;
                if skip == 0 && !self.search.page.log.is_empty() {
                    self.select(Some(0));
                }
            }
            Ok(Outcome::Files(files, info)) => {
                self.details.info = info;
                self.files = files;
                if !self.files.is_empty()
                    && let Some(src) = self.history_source()
                {
                    let view = self.file_view(&src);
                    let index = self
                        .history_path
                        .take()
                        .and_then(|p| view.rows.iter().copied().find(|&i| self.files[i].path == p))
                        .or_else(|| {
                            let pattern = self.search.file_pattern()?;
                            view.rows.iter().copied().find(|&i| {
                                let file = &self.files[i];
                                pattern.is_match(&file.path)
                                    || file.old.as_ref().is_some_and(|p| pattern.is_match(p))
                            })
                        })
                        .or_else(|| view.rows.first().copied());
                    if let Some(i) = index {
                        self.choose(src, i);
                    }
                }
            }
            Ok(Outcome::Diff(patch)) => self.patch = patch,
            Ok(Outcome::Preview(result)) => self.set_conflict(result),
            Ok(Outcome::Saved(preview)) => {
                self.conflict.as_mut().unwrap().saved(*preview);
                ui.toast("冲突文件已保存，尚未暂存").success();
                self.continue_leave(ui, tabs);
            }
            Ok(Outcome::LocalStatus(label, status)) => {
                let resolved = self
                    .selected_file()
                    .is_some_and(|f| f.code == 'U' && !status.unmerged.contains_key(&f.path));
                if resolved {
                    self.conflict = None;
                    self.patch = Patch::note("读取差异…");
                }
                if status.head == *self.repo.current()
                    && status.upstream == self.repo.status.upstream
                    && status.ahead == self.repo.status.ahead
                    && status.behind == self.repo.status.behind
                    && status.has_changes() == self.repo.status.has_changes()
                {
                    let last = self.selected_path();
                    let matches = self.editor.file_filter();
                    let next = resolved
                        .then(|| status.work.iter().position(|f| f.code == 'U' && matches(f)))
                        .flatten();
                    self.repo.status = status.into();
                    self.indices = Default::default();
                    self.pending_views = None;
                    self.editor.marked.clear();
                    tabs.library.update(&self.repo);
                    self.filter = Default::default();
                    self.find = Default::default();
                    self.jump = true;
                    self.reindex();
                    let target =
                        next.map(|i| (Source::Work, self.repo.status.work[i].path.clone()));
                    self.select_with_path(None, target.or(last));
                    ui.toast(format_args!("{label}成功")).success();
                } else {
                    self.notice = format!("{label}成功");
                    self.reload(Focus::Work, Some(status));
                }
            }
            Ok(Outcome::Fetched(pull)) => self.request(Job::ApplyPull(pull)),
            Ok(Outcome::Pulled(status)) => {
                self.notice = "拉取成功".into();
                self.reload(Focus::Work, status);
            }
            Ok(Outcome::Changed(action)) => {
                match &action {
                    Action::AddWorktree { path, .. } if self.forms.worktree.open => {
                        ui.toast("创建工作树成功").success();
                        self.request(Job::OpenWorktree(path.clone()));
                        return;
                    }
                    Action::RemoveWorktree(plan) => tabs.forget_worktree(self, &plan.tree.path),
                    Action::PruneWorktrees(trees) => {
                        for tree in trees {
                            tabs.forget_worktree(self, &tree.path);
                        }
                    }
                    Action::Commit { .. } => {
                        self.draft.clone_from(&self.settings.template);
                        self.editor.reset_options();
                    }
                    Action::Stash { .. } | Action::StashWithOptions { .. } => {
                        self.forms.stash_message.clear()
                    }
                    _ => {}
                }
                self.notice = format!("{}成功", action.label());
                if matches!(
                    action,
                    Action::AddWorktree { .. }
                        | Action::RemoveWorktree(_)
                        | Action::SetWorktreeLock(_)
                        | Action::PruneWorktrees(_)
                ) {
                    self.refresh();
                    return;
                }
                let reset_scope = matches!(
                    action,
                    Action::Switch { .. }
                        | Action::Checkout(_)
                        | Action::BranchAt { .. }
                        | Action::CreateBranch { checkout: true, .. }
                        | Action::Merge { .. }
                        | Action::AbortMerge
                ) && self.repo.scope.reference.as_deref() != Some(Scope::CURRENT);
                if reset_scope {
                    self.scope(self.settings.scope(), Focus::Work);
                    return;
                }
                self.scope(self.repo.scope.clone(), Focus::Work);
            }
            Err(err) => {
                self.leave = None;
                if self.selected.is_some() && self.patch.note == "读取差异…" {
                    self.patch = Patch::note("无法读取差异，请刷新重试。");
                }
                self.error = if self.notice.is_empty() {
                    err
                } else {
                    format!("{}，但刷新失败。\n{err}", std::mem::take(&mut self.notice))
                };
                ui.open_dialog("error");
                if write && !cloned && self.ready() && !self.conflict_dirty() {
                    self.scope(self.repo.scope.clone(), Focus::Work);
                }
            }
        }
    }
    pub fn dispatch(&mut self, ui: &mut Ui<'_>, tabs: &mut Tabs) {
        if self.running.is_some() {
            return;
        }
        let Some(job) = self.queue.take() else {
            return;
        };
        if let Job::Tab(load) = job {
            self.adopt_tab(TabTask::start(*load, ui, self.settings.clone()));
            return;
        }
        if let Job::OpenWorktree(path) = &job
            && let Some(i) = tabs.index_of(self, path)
        {
            tabs.next = Some(i);
            ui.request_repaint();
            return;
        }
        let (send, receive) = mpsc::channel();
        // Suppress flashes on quick refreshes and history reads. Writes and their follow-up
        // refreshes share a continuous indicator, even on fast repositories.
        let show_at = match job {
            Job::Load(_, _, Focus::Keep)
            | Job::Refresh(_, Focus::Keep, _)
            | Job::History(_, Focus::Keep) => ui.elapsed() + Duration::from_millis(150),
            _ => ui.elapsed(),
        };
        let path = match &job {
            Job::Load(path, ..) | Job::External(_, path) | Job::OpenWorktree(path) => path.clone(),
            _ => self.repo.root.clone(),
        };
        let scopes = matches!(job, Job::Load(_, _, Focus::New)).then(|| tabs.scopes(self));
        let git = Git::configured(path, self.settings.clone());
        self.running = Some(Running {
            label: job.label(),
            tab: None,
            show_at,
            receive,
            cancel: git.cancel.clone(),
            load: job.loading(),
            load_focus: job.load_focus(),
            write: job.writing(),
            remote: matches!(
                job,
                Job::Write(
                    Action::Remote { .. }
                        | Action::Pull { .. }
                        | Action::Push { .. }
                        | Action::DeleteRemote { .. }
                ) | Job::Publish(..)
                    | Job::Clone(..)
            ),
        });
        let head = self.repo.current().clone();
        let status = self.repo.status.clone();
        let push = self.editor.push && self.repo.push_target().is_some();
        let wake = ui.waker();
        thread::spawn(move || {
            let result = match job {
                Job::External(tool, _) => tool.launch(&git).map(|()| Outcome::ToolStarted),
                Job::Restore(file, path) => {
                    let groups = tabs::Workspaces::load(&file);
                    let opened = path.map(|p| {
                        Git::configured(p, git.settings.clone())
                            .load(git.settings.scope())
                            .map(Box::new)
                    });
                    Ok(Outcome::Tabs(groups, opened))
                }
                Job::Tab(_) => unreachable!(),
                Job::Publish(committed, action, link) => git
                    .execute(&committed, &action)
                    .map(|()| Outcome::Published(link))
                    .map_err(|e| format!("本地提交已成功，但推送未完成。无需重复提交。\n{e}")),
                Job::Clone(url, path) => git
                    .clone_into(&url, &path)
                    .map(|r| Outcome::Loaded(Box::new(r), Focus::New)),
                Job::Inspect(f) => git.prepare_discard(&f).map(Outcome::Confirm),
                Job::InspectWorktree(tree) => git
                    .prepare_worktree_removal(&tree)
                    .map(Outcome::WorktreeRemoval),
                Job::SaveConflict(mut preview, stage) => {
                    git.save_conflict(&mut preview, stage).and_then(|()| {
                        if stage {
                            return git
                                .status()
                                .map(|s| Outcome::LocalStatus("解决冲突并暂存", Box::new(s)));
                        }
                        Ok(Outcome::Saved(preview))
                    })
                }
                Job::InspectConflict(status, path, op) => git
                    .prepare_conflict(&status, &path, op)
                    .map(|plan| Outcome::Conflict(Box::new(plan))),
                Job::InspectBatch(status, files, reset) => git
                    .prepare_batch(&status, &files, reset)
                    .map(|plan| Outcome::Batch(Box::new(plan))),
                Job::DiscardDiff(file) => Ok(Outcome::DiscardDiff(
                    git.patch(&Source::Work, &file)
                        .unwrap_or_else(|e| Patch::note(&e)),
                )),
                Job::Repository => git
                    .repository_config()
                    .map(|config| Outcome::Repository(Box::new(config))),
                Job::Load(root, scope, Focus::Restore) => match git.load(scope) {
                    Ok(repo) if library::same_path(&repo.root, &root) => {
                        Ok(Outcome::Loaded(Box::new(repo), Focus::Restore))
                    }
                    _ => Ok(Outcome::Unavailable),
                },
                Job::OpenWorktree(path) => git.load(git.settings.scope()).and_then(|repo| {
                    if !library::same_path(&path, &repo.root) {
                        return Err("工作树目录已变化，请刷新后重新打开。".into());
                    }
                    Ok(Outcome::Loaded(Box::new(repo), Focus::New))
                }),
                Job::Load(_, scope, focus) => git
                    .load_with_scope(|root| {
                        scopes
                            .into_iter()
                            .flatten()
                            .find(|(p, _)| library::same_path(root, p))
                            .map_or(scope, |(_, scope)| scope)
                    })
                    .map(|r| Outcome::Loaded(Box::new(r), focus)),
                Job::Refresh(previous, focus, status) => git
                    .refresh(*previous, status.map(|s| *s))
                    .map(|(repo, reuse)| match reuse {
                        true => Outcome::ReuseHistory(Box::new(repo), focus),
                        false => Outcome::Loaded(Box::new(repo), focus),
                    }),
                Job::History(query, focus) => {
                    let scope = query.scope.clone();
                    match git.history_page(*query) {
                        Ok(Some(page)) => Ok(Outcome::History(Box::new(page), focus)),
                        Ok(None) => git.load(scope).map(|r| Outcome::Loaded(Box::new(r), focus)),
                        Err(e) => Err(e),
                    }
                }
                Job::Search(query, skip) => git
                    .search(query, &head, skip)
                    .map(|page| Outcome::Search(page, skip)),
                Job::ApplyPull(pull) => git
                    .apply_pull(pull)
                    .map(|s| Outcome::Pulled(s.map(Box::new))),
                Job::Write(a) => git.start_action(&head, &a).map(|pull| {
                    if let Some(pull) = pull {
                        return Outcome::Fetched(pull);
                    }
                    if push && matches!(a, Action::Commit { .. }) {
                        Outcome::Committed(git.branch_status(&head.branch))
                    } else if matches!(
                        a,
                        Action::Stage { .. }
                            | Action::StageMany { .. }
                            | Action::Hunk(..)
                            | Action::Reverse { .. }
                            | Action::Discard(_)
                            | Action::Conflict(_)
                            | Action::DiscardBatch(_)
                    ) && let Ok(status) = git.status()
                    {
                        Outcome::LocalStatus(a.label(), Box::new(status))
                    } else {
                        Outcome::Changed(a)
                    }
                }),
                Job::Files(Source::History { oid, parent }) => {
                    git.files(&oid, parent.as_deref()).and_then(|files| {
                        git.commit_details(&oid)
                            .map(|info| Outcome::Files(files, info))
                    })
                }
                Job::Files(_) => unreachable!(),
                Job::Diff(Source::Work, file) if file.code == 'U' && !file.submodule => Ok(
                    Outcome::Preview(ConflictEditor::read(&git, &status, &file.path)),
                ),
                Job::Diff(source, file) => git.patch(&source, &file).map(Outcome::Diff),
            };
            let _ = send.send(result);
            wake.wake();
        });
    }
}
