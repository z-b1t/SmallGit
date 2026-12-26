mod actions;
mod operations;
mod patch;
mod process;
mod status;

use crate::graph;
pub use actions::{Action, CommitOptions, Network};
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
#[derive(Clone, Debug)]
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
}
impl Repo {
    pub fn push_target(&self) -> Option<(&str, &str)> {
        let head = self
            .refs
            .iter()
            .find(|r| r.group == 0 && r.name == self.current().branch)?;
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
    pub fn load(&self, mut scope: Scope) -> Result<Repo> {
        let dir = self.text(&["rev-parse", "--show-toplevel"])?;
        if dir.is_empty() {
            return Err("请选择包含工作区的 Git 仓库".into());
        }
        let repo = Self {
            root: PathBuf::from(dir),
            cancel: self.cancel.clone(),
        };
        let status = repo.status()?;
        let refs = repo.refs()?;
        let remotes = repo.text(&["remote"])?.lines().map(str::to_owned).collect();
        if scope
            .reference
            .as_ref()
            .is_some_and(|k| !refs.iter().any(|r| r.key == *k))
        {
            scope.reference = None;
        }
        let author = repo
            .text(&["var", "GIT_AUTHOR_IDENT"])
            .ok()
            .and_then(|line| line.rsplit_once("> ").map(|(name, _)| format!("{name}>")))
            .unwrap_or_else(|| "未设置 Git 用户名或邮箱".into());
        let recent_messages = if status.head.oid.is_empty() {
            Vec::new()
        } else {
            let messages = repo.read(&[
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
        };
        data.comparison = data
            .push_target()
            .and_then(|(r, b)| repo.comparison_url(r, b));
        repo.history(&mut data)?;
        Ok(data)
    }
    fn history(&self, repo: &mut Repo) -> Result<()> {
        let count = format!("-n{}", repo.scope.count + 1);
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
        if let Some(reference) = repo.target() {
            args.push(&reference.oid);
        } else {
            args.extend(["--branches", "--tags"]);
            if repo.scope.remote {
                args.push("--remotes");
            }
            if !repo.current().oid.is_empty() {
                args.push("HEAD");
            }
        }
        args.push("--");
        let bytes = self.read(&args)?;
        let output = String::from_utf8_lossy(&bytes);
        let mut fields = output.split_terminator('\0');
        let mut labels = HashMap::<&str, Vec<usize>>::new();
        for (i, r) in repo.refs.iter().enumerate() {
            if r.group != 2 || repo.scope.remote {
                labels.entry(&r.oid).or_default().push(i);
            }
        }
        let mut log = Vec::new();
        let bad = "Git 历史输出不完整";
        while let Some(id) = fields.next() {
            if log.len() == repo.scope.count {
                repo.more = true;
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
        let head = if repo.target().is_none() {
            &repo.current().oid
        } else {
            ""
        };
        graph::layout(&mut log, head);
        repo.log = log;
        Ok(())
    }
}
