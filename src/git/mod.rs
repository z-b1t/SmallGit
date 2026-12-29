mod actions;
mod blob;
mod conflict;
pub use blob::EXTERNAL_BYTES;
mod discard;
mod identity;
mod index_lock;
#[cfg(target_os = "macos")]
mod macos;
mod network;
mod operations;
mod patch;
mod process;
mod repository;
mod status;
mod worktree;

use crate::graph;
pub use crate::settings::{MergeMode, PullMode};
pub use actions::{Action, CommitOptions, Network, StashScope};
pub use conflict::{ConflictOp, ConflictPlan, ConflictPreview, Resolution, Stages};
pub use discard::DiscardBatch;
pub use identity::Identity;
pub use index_lock::IndexLock;
#[cfg(target_os = "macos")]
pub use macos::is_executable;
pub use network::{FetchedPull, PullOptions, PushBranch, RemoteUrl};
pub use operations::DiscardPlan;
pub use patch::{Hunk, HunkOp, Line, Patch, Source};
pub use process::{Git, Result};
pub use repository::{RemoteEdit, RepositoryConfig, Submodule};
pub use status::{File, Head, Status, StatusSummary};
use std::{collections::HashMap, path::PathBuf};
pub use worktree::{Worktree, WorktreeRemoval, WorktreeStart, same_path};

pub const PAGE: usize = 200;
pub const PRELOAD_FULL: &str = "预加载已达到缓存上限";
pub fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub key: String,
    pub name: String,
    pub oid: String,
    pub group: usize,
    pub upstream: String,
    destination: Option<(String, String)>,
}
impl Reference {
    pub fn destination(&self) -> Option<(&str, &str)> {
        self.destination
            .as_ref()
            .map(|(remote, name)| (remote.as_str(), name.as_str()))
    }
    pub fn is_current_branch(&self, head: &Head) -> bool {
        self.group == 0 && self.name == head.branch
    }
}
#[derive(Default, Debug)]
pub struct Commit {
    pub oid: String,
    pub parents: Vec<String>,
    pub subject: String,
    pub author: String,
    pub date: String,
    pub labels: Vec<usize>,
    pub graph: graph::Row,
}

#[derive(Default)]
pub struct CommitDetails {
    pub email: String,
    pub committer: String,
    pub date: String,
    pub message: String,
}

impl Git {
    pub fn commit_details(&self, oid: &str) -> Result<CommitDetails> {
        let text = self.text(&[
            "log",
            "-1",
            "--no-notes",
            "--no-patch",
            "--encoding=UTF-8",
            "--date=format:%Y-%m-%d %H:%M:%S",
            "--format=%ae%x00%cn%x00%cd%x00%B",
            oid,
            "--",
        ])?;
        let mut fields = text.splitn(4, '\0');
        let mut field = || fields.next().map(str::to_owned).ok_or("提交详情不完整");
        Ok(CommitDetails {
            email: field()?,
            committer: field()?,
            date: field()?
                .replacen('-', "年", 1)
                .replacen('-', "月", 1)
                .replacen(' ', "日 ", 1),
            message: field()?,
        })
    }
}

impl Commit {
    pub fn matches(&self, pattern: &regex::Regex) -> bool {
        pattern.is_match(&self.subject)
            || pattern.is_match(&self.author)
            || pattern.is_match(&self.oid)
            || pattern.is_match(short(&self.oid))
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SearchField {
    #[default]
    All,
    Message,
    Author,
    File,
}

pub struct Search {
    pub field: SearchField,
    pub pattern: Option<regex::Regex>,
    pub dates: Option<std::ops::RangeInclusive<String>>,
}

#[derive(Default)]
pub struct SearchPage {
    pub log: Vec<Commit>,
    pub next: Option<usize>,
}

impl Git {
    pub fn search(&self, query: Search, head: &Head, mut skip: usize) -> Result<SearchPage> {
        use SearchField::*;
        let limit = self.settings.page;
        let files = query.pattern.is_some() && matches!(query.field, All | File);
        let mut args = vec![
            "log",
            "--date-order",
            "--no-show-signature",
            "--no-decorate",
            "--no-notes",
            "--encoding=UTF-8",
            "-z",
            "--format=%x00%H%x00%P%x00%an%x00%ci%x00%s%x00%ae%x00%B",
            "--branches",
            "--remotes",
            "--tags",
        ];
        match files {
            true => args.extend([
                "--root",
                "--diff-merges=first-parent",
                "--no-renames",
                "--name-only",
            ]),
            false => args.push("--no-patch"),
        }
        if !head.oid.is_empty() {
            args.push(&head.oid);
        }
        let query = std::sync::Arc::new(query);
        let mut page = SearchPage::default();
        let mut batch = limit + 1;
        loop {
            let count = format!("-n{batch}");
            let offset = format!("--skip={skip}");
            let mut command = args.clone();
            command.extend([&count, &offset, "--"]);
            let filter = query.clone();
            let (result, scanned) = self.stream(&command, move |pipe| {
                let mut reader = std::io::BufReader::with_capacity(64 * 1024, pipe);
                let mut buf = Vec::new();
                let mut scanned = 0;
                // An empty NUL record starts each commit. Paths between headers include
                // both sides of renames because rename detection is disabled.
                let mut header = status::record(&mut reader, &mut buf)?;
                while header {
                    let mut field = || -> Result<String> {
                        if !status::record(&mut reader, &mut buf)? {
                            return Err("Git 搜索输出不完整".into());
                        }
                        Ok(String::from_utf8_lossy(&buf).into_owned())
                    };
                    let oid = field()?;
                    let parents = field()?;
                    let author = field()?;
                    let mut date = field()?;
                    date.truncate(16);
                    let subject = field()?;
                    let email = field()?;
                    let message = field()?;
                    let in_range = filter.dates.as_ref().is_none_or(|r| r.contains(&date));
                    let mut hit = filter.pattern.as_ref().is_none_or(|p| {
                        (matches!(filter.field, All | Message)
                            && (p.is_match(&oid) || p.is_match(&message) || p.is_match(&subject)))
                            || (matches!(filter.field, All | Author)
                                && (p.is_match(&author) || p.is_match(&email)))
                    });
                    loop {
                        header = status::record(&mut reader, &mut buf)?;
                        if !header || buf.is_empty() {
                            break;
                        }
                        if in_range
                            && !hit
                            && let Some(p) = &filter.pattern
                        {
                            hit = p.is_match(&String::from_utf8_lossy(&buf));
                        }
                    }
                    scanned += 1;
                    if !in_range || !hit {
                        continue;
                    }
                    if page.log.len() == limit {
                        page.next = Some(skip + scanned - 1);
                        std::io::copy(&mut reader, &mut std::io::sink())
                            .map_err(|e| e.to_string())?;
                        break;
                    }
                    page.log.push(Commit {
                        oid,
                        parents: parents.split_whitespace().map(str::to_owned).collect(),
                        author,
                        date,
                        subject,
                        ..Default::default()
                    });
                }
                Ok((page, scanned))
            })?;
            if result.next.is_some() || scanned < batch {
                return Ok(result);
            }
            page = result;
            skip += scanned;
            batch = (batch * 2).min(8192);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub reference: Option<String>,
    pub remote: bool,
    pub count: usize,
}
impl Default for Scope {
    fn default() -> Self {
        Self {
            reference: None,
            remote: true,
            count: PAGE,
        }
    }
}
#[derive(Default, Debug)]
pub struct Repo {
    pub comparison: Option<String>,
    pub author: String,
    pub recent_messages: Vec<String>,
    pub root: PathBuf,
    pub status: std::sync::Arc<Status>,
    pub refs: Vec<Reference>,
    pub worktrees: Vec<Worktree>,
    pub worktree_error: Option<String>,
    pub submodules: Vec<Submodule>,
    pub submodule_error: Option<String>,
    pub remotes: Vec<String>,
    pub urls: Vec<RemoteUrl>,
    pub log: Vec<Commit>,
    pub scope: Scope,
    pub cache_history: bool,
    pub more: bool,
    pub layout: graph::Layout,
}

struct Cursor {
    loaded: usize,
    last: String,
    layout: graph::Layout,
}

pub struct HistoryQuery {
    pub scope: Scope,
    status: std::sync::Arc<Status>,
    refs: Vec<Reference>,
    cursor: Option<Cursor>,
}

pub struct HistoryPage {
    pub scope: Scope,
    pub log: Vec<Commit>,
    pub more: bool,
    pub layout: graph::Layout,
    pub append: bool,
}
impl Repo {
    pub fn main_root(&self) -> &std::path::Path {
        self.worktrees
            .iter()
            .find(|tree| tree.main)
            .map_or(&self.root, |tree| &tree.path)
    }

    pub fn branch_worktree(&self, branch: &str) -> Option<&Worktree> {
        self.worktrees
            .iter()
            .find(|tree| tree.branch.as_deref() == Some(branch))
    }

    pub fn available_branches(&self) -> impl Iterator<Item = &Reference> {
        self.refs.iter().filter(|r| {
            r.group == 0
                && !r.is_current_branch(self.current())
                && self.branch_worktree(&r.name).is_none()
        })
    }

    pub fn remote_branch<'a>(&'a self, target: &'a Reference) -> Option<(&'a RemoteUrl, &'a str)> {
        network::remote_branch(&self.urls, target)
    }

    pub fn pull_request_url(&self, target: &Reference) -> Option<String> {
        let (remote, branch) = self.remote_branch(target)?;
        if remote.masked_fetch {
            return None;
        }
        Git::github_comparison(&remote.fetch, branch)
    }

    pub fn history_query(&self, scope: Scope) -> HistoryQuery {
        let cursor = if self.more
            && scope.count > self.scope.count
            && scope.reference == self.scope.reference
            && scope.remote == self.scope.remote
        {
            self.log.last().map(|last| Cursor {
                loaded: self.log.len(),
                last: last.oid.clone(),
                layout: self.layout.clone(),
            })
        } else {
            None
        };
        HistoryQuery {
            scope,
            status: self.status.clone(),
            refs: self.refs.clone(),
            cursor,
        }
    }

    pub fn apply_page(&mut self, page: HistoryPage) {
        if page.append {
            self.log.extend(page.log);
        } else {
            self.log = page.log;
        }
        self.scope = page.scope;
        self.more = page.more;
        self.layout = page.layout;
    }
    pub fn push_target(&self) -> Option<(&str, &str)> {
        let head = self
            .refs
            .iter()
            .find(|r| r.is_current_branch(self.current()))?;
        let (remote, branch) = head.destination.as_ref()?;
        self.remotes.contains(remote).then_some((remote, branch))
    }
    pub fn name(&self) -> String {
        self.root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
    pub fn target(&self) -> Option<&Reference> {
        self.scope
            .reference
            .as_ref()
            .and_then(|key| self.refs.iter().find(|r| r.key == *key))
    }
    pub fn current(&self) -> &Head {
        &self.status.head
    }
}

impl Git {
    fn comparison_url(&self, remote: &str, branch: &str) -> Option<String> {
        let url = self.text(&["remote", "get-url", "--push", remote]).ok()?;
        Self::github_comparison(&url, branch)
    }

    fn github_comparison(url: &str, branch: &str) -> Option<String> {
        if branch
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
        {
            return None;
        }
        let path = [
            "https://github.com/",
            "git@github.com:",
            "ssh://git@github.com/",
        ]
        .iter()
        .find_map(|prefix| url.strip_prefix(prefix))?
        .trim_end_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        if path.split('/').count() != 2
            || path.split('/').any(|p| matches!(p, "" | "." | ".."))
            || !path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
        {
            return None;
        }
        let mut encoded = String::new();
        for b in branch.bytes() {
            if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) {
                encoded.push(b as char);
            } else {
                encoded.push_str(&format!("%{b:02X}"));
            }
        }
        Some(format!(
            "https://github.com/{path}/compare/{encoded}?expand=1"
        ))
    }
    fn refs(&self) -> Result<Vec<Reference>> {
        self.read_refs(&["refs/heads", "refs/tags", "refs/remotes", "refs/stash"])
    }
    fn read_refs(&self, prefixes: &[&str]) -> Result<Vec<Reference>> {
        let mut refs = Vec::new();
        let mut args = vec![
            "for-each-ref",
            "--sort=refname",
            "--format=%(refname)%00%(objectname)%00%(objecttype)%00%(*objectname)%00%(*objecttype)%00%(symref)%00%(upstream)%00%(upstream:remotename)%00%(upstream:remoteref)",
        ];
        args.extend_from_slice(prefixes);
        let raw = self.text(&args)?;
        let mut has_stash = false;
        for line in raw.lines() {
            let p: Vec<_> = line.split('\0').collect();
            if p.len() != 9 || !p[5].is_empty() {
                continue;
            }
            if p[0] == "refs/stash" {
                has_stash = true;
                continue;
            }
            let oid = if p[2] == "commit" {
                p[1]
            } else if p[4] == "commit" {
                p[3]
            } else {
                continue;
            };
            for (group, prefix) in ["refs/heads/", "refs/tags/", "refs/remotes/"]
                .into_iter()
                .enumerate()
            {
                if let Some(name) = p[0].strip_prefix(prefix) {
                    refs.push(Reference {
                        key: p[0].into(),
                        upstream: p[6].into(),
                        destination: p[8]
                            .strip_prefix("refs/heads/")
                            .map(|b| (p[7].into(), b.into())),
                        name: name.into(),
                        oid: oid.into(),
                        group,
                    });
                }
            }
        }
        if !has_stash {
            return Ok(refs);
        }
        let data = self.read(&["stash", "list", "--format=%H%x00%gd%x00%gs"])?;
        for line in String::from_utf8_lossy(&data).lines() {
            let p: Vec<_> = line.splitn(3, '\0').collect();
            if p.len() == 3 {
                refs.push(Reference {
                    key: format!("stash/{}", p[0]),
                    upstream: String::new(),
                    destination: None,
                    name: format!("{} · {}", p[1], p[2]),
                    oid: p[0].into(),
                    group: 3,
                });
            }
        }
        Ok(refs)
    }
    pub fn load(&self, scope: Scope) -> Result<Repo> {
        self.load_with_scope(|_| scope)
    }
    pub fn load_with_scope(&self, select: impl FnOnce(&std::path::Path) -> Scope) -> Result<Repo> {
        self.load_bounded(select, usize::MAX)
    }
    pub fn load_bounded(
        &self,
        select: impl FnOnce(&std::path::Path) -> Scope,
        budget: usize,
    ) -> Result<Repo> {
        self.read_repo(select, budget, None, None)
            .map(|(repo, _)| repo)
    }

    pub fn refresh(&self, previous: HistoryQuery, status: Option<Status>) -> Result<(Repo, bool)> {
        self.read_repo(
            |_| previous.scope.clone(),
            usize::MAX,
            Some(&previous),
            status,
        )
    }

    fn read_repo(
        &self,
        select: impl FnOnce(&std::path::Path) -> Scope,
        budget: usize,
        previous: Option<&HistoryQuery>,
        status: Option<Status>,
    ) -> Result<(Repo, bool)> {
        // Resolve the top-level path alongside independent repository reads.
        // Only an ordinary worktree root can use the fast path. Subdirectories
        // and linked worktrees still resolve paths and markers through Git.
        let root = || -> Result<Self> {
            let dir = self.text(&["rev-parse", "--show-toplevel"])?;
            if dir.is_empty() {
                return Err("请选择包含工作区的 Git 仓库".into());
            }
            Ok(Self {
                root: PathBuf::from(dir),
                ..self.clone()
            })
        };
        let resolved = (!self.root.join(".git").is_dir()).then(root).transpose()?;
        let git = resolved.as_ref().unwrap_or(self);
        let (repo, status, refs, urls, author, modules, trees) = std::thread::scope(|threads| {
            let status = threads.spawn(|| match status {
                Some(status) => Ok(status),
                None => git.status_with_budget(budget),
            });
            let refs = threads.spawn(|| git.refs());
            let urls = threads.spawn(|| git.remote_urls());
            let modules = threads.spawn(|| git.submodules());
            let trees = threads.spawn(|| git.worktrees());
            let repo = match &resolved {
                Some(r) => r.clone(),
                None if previous.is_some() => self.clone(),
                None => root()?,
            };
            let author = repo
                .text(&["var", "GIT_AUTHOR_IDENT"])
                .ok()
                .and_then(|line| line.rsplit_once("> ").map(|(name, _)| format!("{name}>")))
                .unwrap_or_else(|| "未设置 Git 用户名或邮箱".into());
            Ok::<_, String>((
                repo,
                status.join().map_err(|_| "读取仓库信息失败")??,
                refs.join().map_err(|_| "读取引用失败")??,
                urls.join().map_err(|_| "读取远程仓库失败")??,
                author,
                modules.join().map_err(|_| "读取子模块失败")?,
                trees.join().map_err(|_| "读取工作树失败")?,
            ))
        })?;
        let mut scope = select(&repo.root);
        if scope
            .reference
            .as_ref()
            .is_some_and(|k| !refs.iter().any(|r| r.key == *k))
        {
            scope.reference = None;
        }
        let (submodules, submodule_error) = match modules {
            Ok(modules) => (modules, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        let (worktrees, worktree_error) = match trees {
            Ok(trees) => (trees, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        // A shallow boundary or object replacement can change history without moving HEAD.
        let dir = repo.root.join(".git");
        let cache_history =
            dir.is_dir() && !dir.join("shallow").exists() && blob::preview::plain_refs(&dir);
        let mut data = Repo {
            comparison: None,
            author,
            recent_messages: Vec::new(),
            root: repo.root.clone(),
            status: status.into(),
            refs,
            worktrees,
            worktree_error,
            submodules,
            submodule_error,
            remotes: urls.iter().map(|url| url.name.clone()).collect(),
            urls,
            log: Vec::new(),
            scope,
            cache_history,
            more: false,
            layout: graph::Layout::default(),
        };
        data.comparison = data.push_target().and_then(|(remote, branch)| {
            let url = data.urls.iter().find(|u| u.name == remote)?;
            if url.masked_push || url.push.contains(" · ") {
                return repo.comparison_url(remote, branch);
            }
            Self::github_comparison(&url.push, branch)
        });
        if previous.is_some_and(|old| {
            cache_history
                && data.root == self.root
                && data.scope == old.scope
                && data.status.head == old.status.head
                && data.status.has_changes() == old.status.has_changes()
                && data.refs == old.refs
        }) {
            return Ok((data, true));
        }
        let (page, messages) = std::thread::scope(|threads| {
            let messages = threads.spawn(|| repo.recent_messages(&data.status.head));
            if budget == usize::MAX && data.status.has_changes() {
                threads.spawn(|| repo.warm_previews(&data.status));
            }
            let page = repo.history(&data.scope, &data.status, &data.refs, None)?;
            Ok::<_, String>((
                page.ok_or("读取历史失败")?,
                messages.join().map_err(|_| "读取提交说明失败")??,
            ))
        })?;
        data.recent_messages = messages;
        data.apply_page(page);
        Ok((data, false))
    }
    fn recent_messages(&self, head: &Head) -> Result<Vec<String>> {
        if head.oid.is_empty() {
            return Ok(Vec::new());
        }
        let messages = self.read(&[
            "log",
            "-10",
            "--no-show-signature",
            "--no-notes",
            "--format=%B",
            "-z",
            &head.oid,
            "--",
        ])?;
        Ok(String::from_utf8_lossy(&messages)
            .split_terminator('\0')
            .map(|s| s.trim_end().to_owned())
            .collect())
    }
    /// A changed ref set or mismatched boundary requires a fresh snapshot.
    pub fn history_page(&self, query: HistoryQuery) -> Result<Option<HistoryPage>> {
        let HistoryQuery {
            scope,
            status,
            refs,
            cursor,
        } = query;
        if cursor.is_none() {
            return self.history(&scope, &status, &refs, None);
        }
        std::thread::scope(|threads| {
            // Check the HEAD identity, including detached HEAD, without
            // enumerating the working tree again for each log page.
            let current_head = threads.spawn(|| {
                if status.head.oid.is_empty() {
                    self.status().map(|s| s.head)
                } else {
                    self.history_head()
                }
            });
            let current_refs = threads.spawn(|| self.refs());
            let page = self.history(&scope, &status, &refs, cursor);
            if current_head.join().map_err(|_| "读取状态失败")?? != status.head
                || current_refs.join().map_err(|_| "读取引用失败")?? != refs
            {
                return Ok(None);
            }
            page
        })
    }
    fn history_head(&self) -> Result<Head> {
        let oid = self.text(&["rev-parse", "--verify", "HEAD"])?;
        let raw = self.run(&["symbolic-ref", "-q", "HEAD"], None, 65536, true)?;
        let full = std::str::from_utf8(&raw)
            .map_err(|_| "无法读取分支名称")?
            .trim_end();
        let mut head = Head {
            oid,
            branch: full
                .strip_prefix("refs/heads/")
                .unwrap_or_default()
                .to_owned(),
            ..Default::default()
        };
        self.read_markers(&mut head)?;
        Ok(head)
    }
    fn history(
        &self,
        scope: &Scope,
        status: &Status,
        refs: &[Reference],
        cursor: Option<Cursor>,
    ) -> Result<Option<HistoryPage>> {
        let head = &status.head;
        let target = scope
            .reference
            .as_ref()
            .and_then(|key| refs.iter().find(|r| r.key == *key));
        let loaded = cursor.as_ref().map_or(0, |c| c.loaded);
        let limit = scope.count.saturating_sub(loaded);
        // Include the last displayed commit as a cheap check on topo order.
        let count = format!("-n{}", limit + 1 + usize::from(cursor.is_some()));
        let skip = format!("--skip={}", loaded.saturating_sub(1));
        let mut args = vec![
            "log",
            "--topo-order",
            "--no-show-signature",
            "--no-decorate",
            "--no-notes",
            "--no-patch",
            "--encoding=UTF-8",
            "-z",
            "--format=%H%x00%P%x00%an%x00%ci%x00%s",
            &count,
        ];
        if cursor.is_some() {
            args.push(&skip);
        }
        if let Some(reference) = target {
            args.push(&reference.oid);
        } else {
            args.extend(["--branches", "--tags"]);
            if scope.remote {
                args.push("--remotes");
            }
            if !head.oid.is_empty() {
                args.push("HEAD");
            }
        }
        args.push("--");
        let boundary = cursor.as_ref().map(|c| c.last.clone());
        let rows = self.stream(&args, move |pipe| {
            let mut reader = std::io::BufReader::with_capacity(64 * 1024, pipe);
            let mut buf = Vec::new();
            let mut log = Vec::with_capacity(limit.min(65536));
            let mut overlap = boundary;
            let mut valid = true;
            let mut more = false;
            while status::record(&mut reader, &mut buf)? {
                let oid = String::from_utf8_lossy(&buf).into_owned();
                let mut field = || -> Result<String> {
                    if !status::record(&mut reader, &mut buf)? {
                        return Err("Git 历史输出不完整".into());
                    }
                    Ok(String::from_utf8_lossy(&buf).into_owned())
                };
                let parents = field()?;
                let author = field()?;
                let mut date = field()?;
                let subject = field()?;
                if let Some(last) = overlap.take() {
                    valid = last == oid;
                    continue;
                }
                if log.len() == limit {
                    more = true;
                    continue;
                }
                let mut parents: Vec<_> = parents.split_whitespace().map(str::to_owned).collect();
                parents.shrink_to_fit();
                if date.is_char_boundary(16) {
                    date.truncate(16);
                }
                log.push(Commit {
                    oid,
                    parents,
                    author,
                    date,
                    subject,
                    ..Default::default()
                });
            }
            Ok((valid && overlap.is_none()).then_some((log, more)))
        })?;
        let Some((mut log, more)) = rows else {
            return Ok(None);
        };
        let mut labels = HashMap::<&str, Vec<usize>>::new();
        for (i, r) in refs.iter().enumerate() {
            if r.group != 2 || scope.remote {
                // Keep the checked-out branch visible even in the one-badge compact view.
                let row = labels.entry(&r.oid).or_default();
                if r.is_current_branch(head) {
                    row.insert(0, i);
                } else {
                    row.push(i);
                }
            }
        }
        for row in &mut log {
            row.labels = labels.remove(row.oid.as_str()).unwrap_or_default();
        }
        let append = cursor.is_some();
        // Only the worktree row needs a lane leading into HEAD from above.
        let mut layout = match cursor {
            Some(c) => c.layout,
            None if target.is_none() && status.has_changes() => graph::Layout::new(&head.oid),
            None => graph::Layout::default(),
        };
        layout.extend(&mut log);
        Ok(Some(HistoryPage {
            scope: scope.clone(),
            log,
            more,
            layout,
            append,
        }))
    }
}
