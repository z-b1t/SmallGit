use super::{Git, Reference, Result};
use std::path::{Path, PathBuf};

pub fn same_path(a: &Path, b: &Path) -> bool {
    a == b
        || (cfg!(windows)
            && a.components().count() == b.components().count()
            && a.components()
                .zip(b.components())
                .all(|(x, y)| x.as_os_str().eq_ignore_ascii_case(y.as_os_str())))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub oid: String,
    pub main: bool,
    pub locked: bool,
    pub prunable: bool,
}

impl Worktree {
    pub fn label(&self) -> String {
        self.branch
            .clone()
            .unwrap_or_else(|| format!("分离 HEAD · {}", super::short(&self.oid)))
    }
}

#[derive(Clone, Debug)]
pub enum WorktreeStart {
    Existing(Reference),
    New { branch: String, revision: String },
    Detached(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeRemoval {
    pub tree: Worktree,
    pub ignored: Vec<String>,
}

impl Git {
    pub fn worktrees(&self) -> Result<Vec<Worktree>> {
        let data = self.text(&["worktree", "list", "--porcelain", "-z"])?;
        let mut trees = Vec::new();
        for (index, record) in data.split_terminator("\0\0").enumerate() {
            let mut fields = record.split('\0');
            let path = fields
                .next()
                .and_then(|s| s.strip_prefix("worktree "))
                .ok_or("工作树路径缺失")?;
            let mut tree = Worktree {
                path: path.into(),
                main: index == 0,
                ..Default::default()
            };
            for field in fields {
                let (key, value) = field.split_once(' ').unwrap_or((field, ""));
                match key {
                    "HEAD" => tree.oid = value.into(),
                    "branch" => tree.branch = value.strip_prefix("refs/heads/").map(str::to_owned),
                    "locked" => tree.locked = true,
                    "prunable" => tree.prunable = true,
                    _ => {}
                }
            }
            // A bare repository can own linked worktrees but has no checkout of its own.
            if !tree.oid.is_empty() {
                trees.push(tree);
            }
        }
        Ok(trees)
    }

    pub(super) fn add_worktree(&self, path: &Path, start: &WorktreeStart) -> Result<()> {
        if !path.is_absolute()
            || path.is_file()
            || path.is_dir() && path.read_dir().map_err(|e| e.to_string())?.next().is_some()
        {
            return Err("请选择空目录或尚未创建的工作树目录。".into());
        }
        let path = path.to_str().ok_or("工作树路径编码无效")?;
        let mut args = vec!["worktree", "add"];
        let revision = match start {
            WorktreeStart::Existing(target) => {
                if target.group != 0 || !self.read_refs(&[&target.key])?.contains(target) {
                    return Err("本地分支已变化，请刷新后重新选择。".into());
                }
                self.branch_name(&target.name)?;
                return self.write(&["worktree", "add", "--", path, &target.name], None);
            }
            WorktreeStart::New { branch, revision } => {
                self.branch_name(branch)?;
                args.extend(["-b", branch]);
                revision
            }
            WorktreeStart::Detached(revision) => {
                args.push("--detach");
                revision
            }
        };
        let oid = self.text(&[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{revision}^{{commit}}"),
        ])?;
        let track =
            matches!(start, WorktreeStart::New { .. }) && revision.starts_with("refs/remotes/");
        if track {
            args.push("--track");
        }
        args.extend(["--", path, if track { revision } else { &oid }]);
        self.write(&args, None)
    }

    fn check_worktree(&self, tree: &Worktree) -> Result<()> {
        if tree.main || tree.prunable || !self.worktrees()?.contains(tree) {
            return Err("工作树已变化或不可操作，请刷新后重新选择。".into());
        }
        Ok(())
    }

    pub(super) fn set_worktree_lock(&self, tree: &Worktree) -> Result<()> {
        self.check_worktree(tree)?;
        let operation = if tree.locked { "unlock" } else { "lock" };
        self.write(
            &["worktree", operation, "--", &tree.path.to_string_lossy()],
            None,
        )
    }

    pub fn prepare_worktree_removal(&self, tree: &Worktree) -> Result<WorktreeRemoval> {
        self.check_worktree(tree)?;
        if tree.locked || same_path(&self.root, &tree.path) {
            return Err("无法移除当前或已锁定的工作树。".into());
        }
        let target = Self {
            root: tree.path.clone(),
            ..self.clone()
        };
        let common = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
        if !same_path(
            &tree.path,
            Path::new(&target.text(&["rev-parse", "--show-toplevel"])?),
        ) || !same_path(
            Path::new(&target.text(&common)?),
            Path::new(&self.text(&common)?),
        ) {
            return Err("工作树目录已变化，请刷新后重新检查。".into());
        }
        let mut head = super::Head::default();
        let dir = target.read_markers(&mut head)?;
        if head.rebasing || head.merge.is_some() || dir.join("index.lock").exists() {
            return Err("目标工作树正在执行 Git 操作，请先完成后再移除。".into());
        }
        let status = target.text(&[
            "status",
            "--porcelain=v1",
            "-z",
            "--ignored",
            "--untracked-files=normal",
            "--ignore-submodules=none",
        ])?;
        let mut ignored = Vec::new();
        for entry in status.split_terminator('\0') {
            let Some(path) = entry.strip_prefix("!! ") else {
                return Err("工作树中有未提交的修改或未跟踪文件，请先处理后再移除。".into());
            };
            ignored.push(path.to_owned());
        }
        Ok(WorktreeRemoval {
            tree: tree.clone(),
            ignored,
        })
    }

    pub(super) fn remove_worktree(&self, plan: &WorktreeRemoval) -> Result<()> {
        if self.prepare_worktree_removal(&plan.tree)? != *plan {
            return Err("工作树中的忽略文件已变化，请重新确认。".into());
        }
        self.write(
            &[
                "worktree",
                "remove",
                "--",
                &plan.tree.path.to_string_lossy(),
            ],
            None,
        )
    }

    pub(super) fn prune_worktrees(&self, expected: &[Worktree]) -> Result<()> {
        let stale: Vec<_> = self
            .worktrees()?
            .into_iter()
            .filter(|t| t.prunable)
            .collect();
        if stale.is_empty() || stale != expected {
            return Err("失效工作树列表已变化，请刷新后重新确认。".into());
        }
        self.write(&["worktree", "prune", "--expire", "now"], None)
    }
}
