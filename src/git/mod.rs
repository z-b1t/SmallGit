mod actions;
mod blob;
mod conflict;
pub use blob::EXTERNAL_BYTES;
mod discard;
mod identity;
mod index_lock;
mod network;
mod operations;
mod patch;
mod process;
mod repository;
mod status;

use crate::graph;
pub use crate::settings::{MergeMode, PullMode};
pub use actions::{Action, CommitOptions, Network, StashScope};
pub use conflict::{ConflictOp, ConflictPlan, Stages};
pub use discard::DiscardBatch;
pub use identity::Identity;
pub use index_lock::IndexLock;
pub use network::{FetchedPull, PullOptions, PushBranch, RemoteUrl};
pub use operations::DiscardPlan;
pub use patch::{Hunk, HunkOp, Patch, Source};
pub use process::{Git, Result};
pub use repository::{RemoteEdit, RepositoryConfig, Submodule};
pub use status::{File, Head, Status, StatusSummary};
use std::{collections::HashMap, path::PathBuf};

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
impl Commit {
    // Preserve searches spanning fields without storing a second lowercased
    // copy of every loaded commit when no search is active.
    pub fn matches(&self, query: &str, scratch: &mut String) -> bool {
        if query.is_empty() || self.oid.contains(query) {
            return true;
        }
        scratch.clear();
        scratch.push_str(&self.oid);
        scratch.push(' ');
        scratch.push_str(&self.author);
        scratch.push(' ');
        scratch.push_str(&self.subject);
        if scratch.is_ascii() {
            scratch.make_ascii_lowercase();
            scratch.contains(query)
        } else {
            scratch.to_lowercase().contains(query)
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
    pub submodules: Vec<Submodule>,
    pub submodule_error: Option<String>,
    pub remotes: Vec<String>,
    pub urls: Vec<RemoteUrl>,
    pub log: Vec<Commit>,
    pub scope: Scope,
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
        let mut refs = Vec::new();
        let raw = self.text(&[
            "for-each-ref","--sort=refname",
            "--format=%(refname)%00%(objectname)%00%(objecttype)%00%(*objectname)%00%(*objecttype)%00%(symref)%00%(upstream)%00%(upstream:remotename)%00%(upstream:remoteref)",
            "refs/heads","refs/tags","refs/remotes","refs/stash"
        ])?;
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
        let (repo, (status, recent_messages), refs, urls, author) =
            std::thread::scope(|threads| {
                let metadata = threads.spawn(|| git.metadata(budget));
                let refs = threads.spawn(|| -> Result<_> {
                    let refs = git.refs()?;
                    Ok((refs, git.remote_urls()?))
                });
                let repo = match &resolved {
                    Some(r) => r.clone(),
                    None => root()?,
                };
                let author = repo
                    .text(&["var", "GIT_AUTHOR_IDENT"])
                    .ok()
                    .and_then(|line| line.rsplit_once("> ").map(|(name, _)| format!("{name}>")))
                    .unwrap_or_else(|| "未设置 Git 用户名或邮箱".into());
                let (refs, remotes) = refs.join().map_err(|_| "读取引用失败")??;
                Ok::<_, String>((
                    repo,
                    metadata.join().map_err(|_| "读取仓库信息失败")??,
                    refs,
                    remotes,
                    author,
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
        let (submodules, submodule_error) = match repo.submodules() {
            Ok(modules) => (modules, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        let mut data = Repo {
            comparison: None,
            author,
            recent_messages,
            root: repo.root.clone(),
            status: status.into(),
            refs,
            submodules,
            submodule_error,
            remotes: urls.iter().map(|url| url.name.clone()).collect(),
            urls,
            log: Vec::new(),
            scope,
            more: false,
            layout: graph::Layout::default(),
        };
        let (page, comparison) = std::thread::scope(|threads| {
            let url = data
                .push_target()
                .map(|(remote, branch)| threads.spawn(|| repo.comparison_url(remote, branch)));
            if budget == usize::MAX && data.status.has_changes() {
                threads.spawn(|| repo.warm_previews(&data.status));
            }
            let page = repo.history(&data.scope, &data.status, &data.refs, None)?;
            let comparison = url.and_then(|task| task.join().ok().flatten());
            Ok::<_, String>((page.ok_or("读取历史失败")?, comparison))
        })?;
        data.comparison = comparison;
        data.apply_page(page);
        Ok(data)
    }
    fn metadata(&self, budget: usize) -> Result<(Status, Vec<String>)> {
        let status = self.status_with_budget(budget)?;
        let recent_messages = if status.head.oid.is_empty() {
            Vec::new()
        } else {
            let messages = self.read(&[
                "log",
                "-10",
                "--no-show-signature",
                "--no-notes",
                "--format=%B",
                "-z",
                "HEAD",
                "--",
            ])?;
            String::from_utf8_lossy(&messages)
                .split_terminator('\0')
                .map(|s| s.trim_end().to_owned())
                .collect()
        };
        Ok((status, recent_messages))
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
