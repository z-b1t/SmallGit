use super::{DiscardPlan, File, Git, Head, Reference, Result, Status};
#[derive(Clone, Debug, Default)]
pub struct CommitOptions {
    pub amend: bool,
    pub skip_hooks: bool,
    pub sign: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    Fetch,
    Pull,
    Push,
}
impl Network {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fetch => "获取",
            Self::Pull => "拉取",
            Self::Push => "推送",
        }
    }
}
#[derive(Clone, Debug)]
pub enum StashScope {
    Staged(std::sync::Arc<Vec<u8>>),
    Selected(Vec<File>),
    Work {
        keep_index: bool,
        untracked: bool,
        all: bool,
    },
}
#[derive(Clone, Debug)]
pub enum Action {
    Pull {
        remote: super::RemoteUrl,
        branch: String,
        options: super::PullOptions,
    },
    Push {
        remote: super::RemoteUrl,
        branches: Vec<super::PushBranch>,
        tags: bool,
    },
    CreateBranch {
        branch: String,
        revision: String,
        checkout: bool,
    },
    DeleteBranch(Reference),
    AddWorktree {
        path: std::path::PathBuf,
        start: super::WorktreeStart,
    },
    SetWorktreeLock(super::Worktree),
    RemoveWorktree(super::WorktreeRemoval),
    PruneWorktrees(Vec<super::Worktree>),
    DeleteRemote {
        remote: super::RemoteUrl,
        target: Reference,
    },
    Configure(Box<super::RepositoryConfig>),
    RecoverIndexLock(super::IndexLock),
    DeleteSubmodule(super::Submodule),
    SetSubmoduleUrl {
        target: super::Submodule,
        url: String,
    },
    DiscardBatch(Box<super::DiscardBatch>),
    Conflict(Box<super::ConflictPlan>),
    Hunk(super::HunkOp, super::Hunk),
    Reverse {
        source: super::Source,
        file: File,
        hunk: Option<usize>,
    },
    Checkout(Reference),
    StageMany {
        files: Vec<File>,
        add: bool,
    },
    Stage {
        file: Option<File>,
        add: bool,
    },
    Commit {
        options: CommitOptions,
        message: String,
        index: std::sync::Arc<Vec<u8>>,
    },
    Switch {
        branch: String,
        create: bool,
    },
    BranchAt {
        branch: String,
        oid: String,
    },
    Merge {
        source: Reference,
        mode: super::MergeMode,
    },
    AbortMerge,
    Discard(DiscardPlan),
    Stash {
        message: String,
        untracked: bool,
    },
    StashWithOptions {
        message: String,
        scope: StashScope,
    },
    ApplyStash {
        entry: Reference,
        index: bool,
    },
    Remote {
        kind: Network,
        remote: String,
        branch: String,
    },
}
impl Action {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Pull { .. } => "拉取",
            Self::Push { .. } => "推送",
            Self::CreateBranch { .. } => "创建分支",
            Self::DeleteBranch(_) => "删除分支",
            Self::AddWorktree { .. } => "创建工作树",
            Self::SetWorktreeLock(tree) if tree.locked => "解锁工作树",
            Self::SetWorktreeLock(_) => "锁定工作树",
            Self::RemoveWorktree(_) => "移除工作树",
            Self::PruneWorktrees(_) => "清理失效工作树",
            Self::DeleteRemote { .. } => "删除远程分支",
            Self::Configure(_) => "保存仓库设置",
            Self::RecoverIndexLock(_) => "备份并解除索引锁",
            Self::DeleteSubmodule(_) => "删除子模块",
            Self::SetSubmoduleUrl { .. } => "更改子模块源 URL",
            Self::DiscardBatch(_) => "丢弃更改",
            Self::Conflict(plan) => plan.op().label(),
            Self::Hunk(super::HunkOp::Stage, _) => "暂存区块",
            Self::Hunk(super::HunkOp::Unstage, _) => "取消暂存区块",
            Self::Hunk(super::HunkOp::Discard, _) => "丢弃区块",
            Self::Reverse { hunk: Some(_), .. } => "回滚区块",
            Self::Reverse { hunk: None, .. } => "回滚整个文件",
            Self::Stage { add: true, .. } | Self::StageMany { add: true, .. } => "暂存",
            Self::Stage { add: false, .. } | Self::StageMany { add: false, .. } => "取消暂存",
            Self::Checkout(_) => "切换分支",
            Self::Commit { .. } => "提交",
            Self::Switch { create: true, .. } => "创建并切换分支",
            Self::Switch { .. } => "切换分支",
            Self::BranchAt { .. } => "从提交创建并切换分支",
            Self::Merge { .. } => "合并分支",
            Self::AbortMerge => "中止合并",
            Self::Discard(plan) if plan.file.can_remove() => "移除新增文件",
            Self::Discard(_) => "丢弃未暂存修改",
            Self::Stash { .. } | Self::StashWithOptions { .. } => "贮藏更改",
            Self::ApplyStash { .. } => "恢复贮藏",
            Self::Remote { kind, .. } => kind.label(),
        }
    }
}
fn matches_batch(current: &[File], files: &[File]) -> bool {
    if files.is_empty() || files.iter().any(|f| f.code == 'U') {
        return false;
    }
    if files.len() <= 4 {
        return files.iter().all(|f| current.contains(f));
    }
    // Path alone cannot distinguish a rename or a concurrent status change.
    let index: std::collections::HashSet<_> = current.iter().collect();
    files.iter().all(|file| index.contains(file))
}

// Even a literal Git pathspec names an entire subtree. A file/directory
// replacement can implicitly stage (or restore) unselected descendants,
// and adding a child may also remove a tracked file at an ancestor.
pub(super) fn checked_paths<'a>(current: &[File], selected: &'a [File]) -> Result<Vec<&'a str>> {
    use std::collections::HashSet;
    fn paths(f: &File) -> impl Iterator<Item = &str> {
        std::iter::once(f.path.trim_end_matches('/'))
            .chain(f.old.as_deref().filter(|_| f.code == 'R'))
    }
    fn ancestors(path: &str) -> impl Iterator<Item = &str> {
        path.match_indices('/').map(|(i, _)| &path[..i])
    }

    let names: HashSet<_> = selected.iter().flat_map(paths).collect();
    let parents: HashSet<_> = names.iter().flat_map(|p| ancestors(p)).collect();
    for path in current.iter().flat_map(paths) {
        if !names.contains(path)
            && (parents.contains(path) || ancestors(path).any(|p| names.contains(p)))
        {
            return Err(format!(
                "文件与同名目录发生替换，操作还会影响未选择的路径「{path}」。请核对并一起选择相关更改。"
            ));
        }
    }
    // A parent pathspec already covers its children. Passing both can
    // cause restore to reject the redundant child as unmatched.
    Ok(selected
        .iter()
        .flat_map(paths)
        .filter(|path| !ancestors(path).any(|p| names.contains(p)))
        .collect())
}

impl Git {
    pub fn execute(&self, expected: &Head, action: &Action) -> Result<()> {
        if let Some(pull) = self.start_action(expected, action)? {
            self.apply_pull(pull)?;
        }
        Ok(())
    }

    pub fn start_action(
        &self,
        expected: &Head,
        action: &Action,
    ) -> Result<Option<super::FetchedPull>> {
        let now = match action {
            Action::Push { .. } => self.branch_status(&expected.branch)?,
            Action::Pull { options, .. } => self.pull_status(options.mode, &expected.branch)?,
            Action::Remote {
                kind,
                remote,
                branch,
            } => std::thread::scope(|threads| {
                let status = threads.spawn(|| match kind {
                    Network::Pull => self.pull_status(self.settings.pull, &expected.branch),
                    Network::Push | Network::Fetch => self.branch_status(&expected.branch),
                });
                if remote.starts_with('-') || !self.text(&["remote"])?.lines().any(|s| s == remote)
                {
                    return Err("远程仓库已变化，请重新选择。".into());
                }
                if *kind == Network::Push {
                    self.branch_name(branch)?;
                }
                status.join().map_err(|_| "读取分支失败")?
            })?,
            Action::Commit { .. } => {
                self.preflight(&["--untracked-files=no", "--ignore-submodules=dirty"])?
            }
            Action::Stage { file, add } => self.stage_status(file.as_slice(), *add)?,
            Action::StageMany { files, add } => self.stage_status(files, *add)?,
            _ => self.status()?,
        };
        if now.head != *expected {
            return Err("分支或 HEAD 已发生变化，请确认刷新后的仓库再试。".into());
        }
        if now.head.rebasing
            && matches!(
                action,
                Action::Commit { .. }
                    | Action::CreateBranch { .. }
                    | Action::DeleteBranch(_)
                    | Action::DeleteRemote { .. }
                    | Action::Pull { .. }
                    | Action::Push { .. }
                    | Action::Checkout(_)
                    | Action::Switch { .. }
                    | Action::BranchAt { .. }
                    | Action::Remote {
                        kind: Network::Pull | Network::Push,
                        ..
                    }
            )
        {
            return Err(
                "变基尚未完成。解决冲突并暂存后，在终端运行 git rebase --continue。".into(),
            );
        }
        match action {
            Action::Pull {
                remote,
                branch,
                options,
            } => {
                self.check_remote(remote)?;
                return self
                    .fetch_pull(&now, &remote.name, branch, *options)
                    .map(Some);
            }
            Action::Push {
                remote,
                branches,
                tags,
            } => self.push_branches(remote, branches, *tags)?,
            Action::DeleteRemote { remote, target } => self.delete_remote(remote, target)?,
            Action::Configure(config) => self.configure(config)?,
            Action::AddWorktree { path, start } => self.add_worktree(path, start)?,
            Action::SetWorktreeLock(tree) => self.set_worktree_lock(tree)?,
            Action::RemoveWorktree(plan) => self.remove_worktree(plan)?,
            Action::PruneWorktrees(trees) => self.prune_worktrees(trees)?,
            Action::RecoverIndexLock(lock) => {
                if now.index_lock.as_ref() != Some(lock) {
                    return Err("索引锁已变化或已释放，请刷新后重新检查。".into());
                }
                lock.recover()?;
            }
            Action::DeleteSubmodule(target) => {
                self.check_submodule(target)?;
                self.write(&["rm", "--", &target.path], None)?;
            }
            Action::SetSubmoduleUrl { target, url } => {
                let relative = url.starts_with("./") || url.starts_with("../");
                if !relative || url.chars().any(char::is_control) {
                    Self::validate_url(url)?;
                }
                self.check_submodule(target)?;
                self.write(
                    &[
                        "config",
                        "--file",
                        ".gitmodules",
                        &format!("submodule.{}.url", target.name),
                        url,
                    ],
                    None,
                )?;
                self.write(&["submodule", "sync", "--", &target.path], None)
                    .map_err(|e| format!(".gitmodules 已更新，但本地同步失败。\n{e}"))?;
            }
            Action::DiscardBatch(plan) => self.discard_batch(&now, plan)?,
            Action::Conflict(plan) => self.resolve_conflict(&now, plan)?,
            Action::CreateBranch {
                branch,
                revision,
                checkout,
            } => {
                self.branch_name(branch)?;
                let oid = self.text(&[
                    "rev-parse",
                    "--verify",
                    "--end-of-options",
                    &format!("{revision}^{{commit}}"),
                ])?;
                if *checkout {
                    self.write(
                        &["switch", "--no-overwrite-ignore", "-c", branch, &oid],
                        None,
                    )?;
                } else {
                    self.write(&["branch", "--", branch, &oid], None)?;
                }
            }
            Action::DeleteBranch(target) => {
                if target.group != 0
                    || target.is_current_branch(expected)
                    || !self.refs()?.contains(target)
                {
                    return Err("不能删除当前分支或已变化的分支，请刷新后重试。".into());
                }
                self.branch_name(&target.name)?;
                self.write(&["branch", "-d", "--", &target.name], None)?;
            }
            Action::Hunk(op, hunk) => self.apply_hunk(&now, *op, hunk)?,
            Action::Reverse { source, file, hunk } => self.reverse(&now, source, file, *hunk)?,
            Action::Stage { file, add } => self.stage(&now, file.as_ref(), *add)?,
            Action::Checkout(reference) => self.checkout(&now, reference)?,
            Action::StageMany { files, add } => self.stage_many(&now, files, *add)?,
            Action::Commit {
                message,
                index,
                options,
            } => {
                if message.trim().is_empty()
                    || (now.staged.is_empty() && now.head.merge.is_none() && !options.amend)
                    || (options.amend && (now.head.merge.is_some() || now.head.oid.is_empty()))
                    || now.conflicts != 0
                {
                    return Err("请检查提交说明、暂存区及冲突状态。".into());
                }
                if now.index != *index {
                    return Err("暂存区已被其他程序修改，请重新检查待提交文件。".into());
                }
                let mut args = vec!["commit", "--quiet", "-F", "-"];
                if options.amend {
                    args.push("--amend");
                }
                if options.skip_hooks {
                    args.push("--no-verify");
                }
                if options.sign {
                    args.push("--gpg-sign");
                }
                self.write(&args, Some(message.as_bytes().to_owned()))?;
            }
            Action::Switch { branch, create } => {
                self.branch_name(branch)?;
                if *create {
                    self.write(&["switch", "--no-overwrite-ignore", "-c", branch], None)?;
                } else {
                    self.write(
                        &[
                            "switch",
                            "--no-overwrite-ignore",
                            "--no-guess",
                            "--",
                            branch,
                        ],
                        None,
                    )?;
                }
            }
            Action::BranchAt { branch, oid } => {
                self.branch_name(branch)?;
                if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err("无效的提交 ID".into());
                }
                self.write(
                    &["switch", "--no-overwrite-ignore", "-c", branch, oid],
                    None,
                )?;
            }
            Action::Merge { source, mode } => self.merge(&now, source, *mode)?,
            Action::AbortMerge => {
                if now.head.merge.is_none() {
                    return Err("当前没有正在进行的合并。".into());
                }
                self.write(&["merge", "--abort"], None)?;
            }
            Action::Discard(plan) => self.discard(&now, plan)?,
            Action::Stash { message, untracked } => self.stash(
                &now,
                message,
                &StashScope::Work {
                    untracked: *untracked,
                    keep_index: false,
                    all: false,
                },
            )?,
            Action::StashWithOptions { message, scope } => self.stash(&now, message, scope)?,
            Action::ApplyStash { entry, index } => self.apply_stash(&now, entry, *index)?,
            Action::Remote {
                kind,
                remote,
                branch,
            } => match kind {
                Network::Fetch => {
                    self.write(&["fetch", remote], None)?;
                }
                Network::Pull => {
                    return self
                        .fetch_pull(
                            &now,
                            remote,
                            branch,
                            super::PullOptions::new(self.settings.pull),
                        )
                        .map(Some);
                }
                Network::Push => {
                    if now.head.branch.is_empty() || now.head.oid.is_empty() {
                        return Err("请先切换到有提交的本地分支。".into());
                    }
                    let spec = format!("refs/heads/{}:refs/heads/{branch}", now.head.branch);
                    let mut args = vec!["push", "--no-force", "--no-follow-tags"];
                    if now.upstream.is_empty() {
                        args.push("--set-upstream");
                    }
                    args.extend([remote.as_str(), spec.as_str()]);
                    self.write(&args, None)?;
                }
            },
        }
        Ok(None)
    }
    pub(super) fn branch_name(&self, name: &str) -> Result<()> {
        if name.starts_with('-')
            || name.is_empty()
            || self.text(&["check-ref-format", "--branch", name])? != name
        {
            return Err("无效的分支名称".into());
        }
        Ok(())
    }
    fn checkout(&self, status: &Status, target: &Reference) -> Result<()> {
        let refs = self.refs()?;
        if !matches!(target.group, 0 | 2) || !refs.contains(target) {
            return Err("分支已变化，请刷新后重试。".into());
        }
        if status.conflicts > 0 || status.head.merge.is_some() {
            return Err("请先解决冲突或完成当前合并。".into());
        }
        let mut name = target.name.as_str();
        let mut create = false;
        if target.group == 2 {
            let tracking: Vec<_> = refs
                .iter()
                .filter(|r| r.group == 0 && r.upstream == target.key)
                .collect();
            if tracking.iter().any(|r| r.name == status.head.branch) {
                return Ok(());
            }
            if tracking.len() > 1 {
                return Err("多个本地分支跟踪此分支，请直接双击要切换的本地分支。".into());
            }
            if let Some(local) = tracking.first() {
                name = &local.name;
            } else {
                let remotes = self.text(&["remote"])?;
                name = remotes
                    .lines()
                    .filter_map(|r| target.name.strip_prefix(&format!("{r}/")))
                    .min_by_key(|s| s.len())
                    .ok_or("找不到对应远程仓库，请先获取。")?;
                if refs.iter().any(|r| r.group == 0 && r.name == name) {
                    return Err("同名本地分支未跟踪此远程分支。请检查后直接切换本地分支。".into());
                }
                create = true;
            }
        }
        self.branch_name(name)?;
        if create {
            self.write(
                &[
                    "switch",
                    "--no-overwrite-ignore",
                    "--track",
                    "-c",
                    name,
                    "--",
                    &target.key,
                ],
                None,
            )?;
        } else if name != status.head.branch {
            self.write(
                &["switch", "--no-overwrite-ignore", "--no-guess", "--", name],
                None,
            )?;
        }
        Ok(())
    }
    fn stage_status(&self, files: &[File], add: bool) -> Result<Status> {
        // A tracked modification cannot replace a directory. Other paths
        // need the full set of rename sources, ancestors and descendants.
        if let [file] = files
            && file.code == 'M'
            && !file.submodule
            && file.old.is_none()
        {
            return self.preflight(&["--untracked-files=no", "--", &file.path]);
        }
        if !add {
            return self.preflight(&["--untracked-files=no"]);
        }
        self.status()
    }
    fn stage_many(&self, status: &Status, files: &[File], add: bool) -> Result<()> {
        let current = if add { &status.work } else { &status.staged };
        if !matches_batch(current, files) {
            return Err("文件状态已变化或存在冲突，请刷新后重试。".into());
        }
        let mut bytes = Vec::new();
        for path in checked_paths(current, files)? {
            bytes.extend_from_slice(path.as_bytes());
            bytes.push(0);
        }
        let mut args = if add {
            vec!["add", "-A"]
        } else if status.head.oid.is_empty() {
            vec!["rm", "--cached", "--ignore-unmatch"]
        } else {
            vec!["restore", "--staged"]
        };
        args.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        self.write(&args, Some(bytes))?;
        Ok(())
    }
    pub(super) fn stage(&self, status: &Status, file: Option<&File>, add: bool) -> Result<()> {
        if let Some(f) = file {
            let expected = if add { &status.work } else { &status.staged };
            checked_paths(expected, std::slice::from_ref(f))?;
            if !expected.contains(f) {
                return Err("文件状态已变化，请刷新后重试。".into());
            }
        } else if status.conflicts > 0 {
            return Err("存在冲突，请先逐个处理文件。".into());
        }
        let mut args = if add {
            vec!["add", "-A", "--"]
        } else if status.head.oid.is_empty() {
            vec!["rm", "-r", "--cached", "--ignore-unmatch", "--"]
        } else {
            vec!["restore", "--staged", "--"]
        };
        if let Some(f) = file {
            f.paths(&mut args);
        } else {
            args.push(".");
        }
        self.write(&args, None)?;
        Ok(())
    }
}
