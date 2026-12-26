mod actions;
mod identity;
#[cfg(target_os = "macos")]
mod macos;
mod operations;
mod patch;
mod process;
mod status;

use crate::graph;
pub use crate::settings::{MergeMode, PullMode};
pub use actions::{Action, CommitOptions, Network};
pub use identity::Identity;
#[cfg(target_os = "macos")]
pub use macos::is_executable;
pub use operations::DiscardPlan;
pub use patch::{Hunk, HunkOp, Patch, Source};
pub use process::{Git, Result};
pub use status::{File, Head, Status};
use std::{collections::HashMap, path::PathBuf};

pub const PAGE: usize = 200;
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
    pub search: String,
    pub graph: graph::Row,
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
    pub status: Status,
    pub refs: Vec<Reference>,
    pub remotes: Vec<String>,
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
    head: Head,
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
            head: self.current().clone(),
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
        let path = [
            "https://github.com/",
            "git@github.com:",
            "ssh://git@github.com/",
        ]
        .iter()
        .find_map(|prefix| url.strip_prefix(prefix))?
        .trim_end_matches('/')
        .trim_end_matches(".git");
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
            "refs/heads","refs/tags","refs/remotes"
        ])?;
        for line in raw.lines() {
            let p: Vec<_> = line.split('\0').collect();
            if p.len() != 9 || !p[5].is_empty() {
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
        let dir = self.text(&["rev-parse", "--show-toplevel"])?;
        if dir.is_empty() {
            return Err("请选择包含工作区的 Git 仓库".into());
        }
        let dir = PathBuf::from(dir);
        #[cfg(target_os = "macos")]
        let dir = dir
            .canonicalize()
            .map_err(|e| format!("无法访问仓库目录。{e}"))?;
        let repo = Self {
            root: dir,
            settings: self.settings.clone(),
            cancel: self.cancel.clone(),
        };
        let mut scope = select(&repo.root);
        // Independent reads run in three bounded lanes. Only the message log
        // depends on status, and the history scope depends on the refs.
        let ((status, recent_messages), refs, remotes, author) = std::thread::scope(|threads| {
            let metadata = threads.spawn(|| repo.metadata());
            let refs = threads.spawn(|| repo.refs());
            let remotes = repo.text(&["remote"])?;
            let author = repo
                .text(&["var", "GIT_AUTHOR_IDENT"])
                .ok()
                .and_then(|line| line.rsplit_once("> ").map(|(name, _)| format!("{name}>")))
                .unwrap_or_else(|| "未设置 Git 用户名或邮箱".into());
            Ok::<_, String>((
                metadata.join().map_err(|_| "读取仓库信息失败")??,
                refs.join().map_err(|_| "读取引用失败")??,
                remotes.lines().map(str::to_owned).collect(),
                author,
            ))
        })?;
        if scope
            .reference
            .as_ref()
            .is_some_and(|k| !refs.iter().any(|r| r.key == *k))
        {
            scope.reference = None;
        }
        let mut data = Repo {
            comparison: None,
            author,
            recent_messages,
            root: repo.root.clone(),
            status,
            refs,
            remotes,
            log: Vec::new(),
            scope,
            more: false,
            layout: graph::Layout::default(),
        };
        data.comparison = data
            .push_target()
            .and_then(|(r, b)| repo.comparison_url(r, b));
        let page = repo
            .history(&data.scope, data.current(), &data.refs, None)?
            .ok_or("读取历史失败")?;
        data.apply_page(page);
        Ok(data)
    }
    fn metadata(&self) -> Result<(Status, Vec<String>)> {
        let status = self.status()?;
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
            head,
            refs,
            cursor,
        } = query;
        if cursor.is_none() {
            return self.history(&scope, &head, &refs, None);
        }
        std::thread::scope(|threads| {
            let status = threads.spawn(|| self.status());
            let current_refs = threads.spawn(|| self.refs());
            let page = self.history(&scope, &head, &refs, cursor);
            if status.join().map_err(|_| "读取状态失败")??.head != head
                || current_refs.join().map_err(|_| "读取引用失败")?? != refs
            {
                return Ok(None);
            }
            page
        })
    }
    fn history(
        &self,
        scope: &Scope,
        head: &Head,
        refs: &[Reference],
        cursor: Option<Cursor>,
    ) -> Result<Option<HistoryPage>> {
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
        let bytes = self.read(&args)?;
        let output = String::from_utf8_lossy(&bytes);
        let mut fields = output.split_terminator('\0');
        if let Some(cursor) = &cursor {
            // The overlap contains the same five NUL-delimited fields as a
            // normal record. Consume the complete record before parsing rows.
            if fields.next() != Some(cursor.last.as_str()) || fields.nth(3).is_none() {
                return Ok(None);
            }
        }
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
        let mut log = Vec::new();
        let mut more = false;
        let bad = "Git 历史输出不完整";
        while let Some(id) = fields.next() {
            if log.len() == limit {
                more = true;
                break;
            }
            let parents = fields
                .next()
                .ok_or(bad)?
                .split_whitespace()
                .map(str::to_owned)
                .collect();
            let author = fields.next().ok_or(bad)?.to_owned();
            let date = fields.next().ok_or(bad)?.chars().take(16).collect();
            let subject = fields.next().ok_or(bad)?.to_owned();
            let search = format!("{id} {author} {subject}").to_lowercase();
            log.push(Commit {
                oid: id.into(),
                parents,
                author,
                date,
                subject,
                labels: labels.remove(id).unwrap_or_default(),
                search,
                ..Default::default()
            });
        }
        let append = cursor.is_some();
        let mut layout = cursor
            .map(|c| c.layout)
            .unwrap_or_else(|| graph::Layout::new(if target.is_none() { &head.oid } else { "" }));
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
