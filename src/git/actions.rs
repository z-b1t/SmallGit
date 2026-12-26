use super::{File, Git, Head, Result, Status};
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
pub enum Action {
    Stage {
        file: Option<File>,
        add: bool,
    },
    Commit {
        message: String,
        index: Vec<(String, String, String)>,
    },
    Switch {
        branch: String,
        create: bool,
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
            Self::Stage { add: true, .. } => "暂存",
            Self::Stage { add: false, .. } => "取消暂存",
            Self::Commit { .. } => "提交",
            Self::Switch { create: true, .. } => "创建并切换分支",
            Self::Switch { .. } => "切换分支",
            Self::Remote { kind, .. } => kind.label(),
        }
    }
}
impl Git {
    pub fn execute(&self, expected: &Head, action: &Action) -> Result<()> {
        let now = self.status()?;
        if now.head != *expected {
            return Err("分支或 HEAD 已发生变化，请确认刷新后的仓库再试。".into());
        }
        match action {
            Action::Stage { file, add } => self.stage(&now, file.as_ref(), *add)?,
            Action::Commit { message, index } => {
                if message.trim().is_empty() || now.staged.is_empty() || now.conflicts != 0 {
                    return Err("请检查提交说明、暂存区及冲突状态。".into());
                }
                if now.index != *index {
                    return Err("暂存区已被其他程序修改，请重新检查待提交文件。".into());
                }
                self.run(
                    &["commit", "-F", "-"],
                    Some(message.as_bytes()),
                    1024 * 1024,
                    false,
                )?;
            }
            Action::Switch { branch, create } => {
                self.branch_name(branch)?;
                if *create {
                    self.read(&["switch", "-c", branch])?;
                } else {
                    self.read(&["switch", "--no-guess", "--", branch])?;
                }
            }
            Action::Remote {
                kind,
                remote,
                branch,
            } => {
                if remote.starts_with('-') || !self.text(&["remote"])?.lines().any(|s| s == remote)
                {
                    return Err("远程仓库已变化，请重新选择。".into());
                }
                if *kind != Network::Fetch {
                    if now.head.branch.is_empty() || now.head.oid.is_empty() {
                        return Err("请先切换到有提交的本地分支。".into());
                    }
                    self.branch_name(branch)?;
                }
                match kind {
                    Network::Fetch => {
                        self.read(&["fetch", remote])?;
                    }
                    Network::Pull => {
                        if !now.work.is_empty() || !now.staged.is_empty() {
                            return Err("请先处理本地更改，再执行仅快进拉取。".into());
                        }
                        self.read(&[
                            "pull",
                            "--ff-only",
                            "--no-rebase",
                            "--no-autostash",
                            remote,
                            &format!("refs/heads/{branch}"),
                        ])?;
                    }
                    Network::Push => {
                        let spec = format!("refs/heads/{}:refs/heads/{branch}", now.head.branch);
                        let mut args = vec!["push", "--no-force", "--no-follow-tags"];
                        if now.upstream.is_empty() {
                            args.push("--set-upstream");
                        }
                        args.extend([remote.as_str(), spec.as_str()]);
                        self.read(&args)?;
                    }
                }
            }
        }
        Ok(())
    }
    fn branch_name(&self, name: &str) -> Result<()> {
        if name.starts_with('-')
            || name.is_empty()
            || self.text(&["check-ref-format", "--branch", name])? != name
        {
            return Err("无效的分支名称".into());
        }
        Ok(())
    }
    fn stage(&self, status: &Status, file: Option<&File>, add: bool) -> Result<()> {
        if let Some(f) = file {
            let expected = if add { &status.work } else { &status.staged };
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
        self.read(&args)?;
        Ok(())
    }
}
