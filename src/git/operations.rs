use super::{File, Git, Reference, Repo, Result, StashScope, Status, actions::checked_paths};
use std::{fs, path::Path};

/// A confirmation is valid only for this exact index entry and worktree version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscardPlan {
    pub file: File,
    index: Vec<u8>,
    content: Option<String>,
}

impl File {
    pub fn can_discard(&self) -> bool {
        matches!(self.code, 'M' | 'D') && self.old.is_none()
    }
}

impl Status {
    pub fn has_changes(&self) -> bool {
        !self.work.is_empty() || !self.staged.is_empty()
    }
    pub fn clean(&self) -> bool {
        !self.has_changes() && self.head.merge.is_none() && !self.head.rebasing
    }
    pub fn stash_blocker(&self, untracked: bool, all: bool) -> Option<&'static str> {
        if self.head.oid.is_empty() {
            Some("首次提交后才能贮藏。")
        } else if self.head.merge.is_some() || self.head.rebasing || self.conflicts != 0 {
            Some("请先完成合并、变基或解决冲突。")
        } else if all {
            // Ignored files do not appear in the regular status snapshot.
            None
        } else if self.clean() {
            Some("工作区干净，没有可贮藏的更改。")
        } else if !untracked && self.staged.is_empty() && self.work.iter().all(|f| f.code == '?') {
            Some("只有未跟踪文件，请勾选「未跟踪的文件」。")
        } else {
            None
        }
    }
    pub fn can_apply_stash(&self) -> bool {
        self.head.merge.is_none()
            && !self.head.rebasing
            && self.staged.is_empty()
            && self.work.iter().all(|f| f.code == '?')
    }
    pub fn merge_blocker(&self) -> Option<&'static str> {
        if self.head.rebasing {
            Some("请先完成当前变基。")
        } else if self.head.merge.is_some() {
            Some("当前合并尚未结束，请先完成或中止它。")
        } else if self.head.branch.is_empty() || self.head.oid.is_empty() {
            Some("请先切换到有提交的本地分支。")
        } else if !self.clean() {
            Some("工作区有本地更改，请先提交或贮藏，包括未跟踪文件。")
        } else {
            None
        }
    }
}

impl Git {
    pub fn validate_url(url: &str) -> Result<()> {
        let invalid = "请输入 HTTPS、SSH 仓库地址或本地仓库的绝对路径。";
        if url.is_empty() || url.starts_with('-') || url.chars().any(char::is_control) {
            return Err(invalid.into());
        }
        if let Some((scheme, rest)) = url.split_once("://") {
            let host = rest.split('/').next().unwrap_or_default();
            if !matches!(scheme, "https" | "ssh" | "file") || (scheme != "file" && host.is_empty())
            {
                return Err(invalid.into());
            }
            if host
                .rsplit_once('@')
                .is_some_and(|(user, _)| scheme != "ssh" || user.contains(':'))
                || rest.contains(['?', '#'])
            {
                return Err(
                    "请移除地址中的凭据和查询参数，使用系统 Git 凭据管理器或 SSH 密钥。".into(),
                );
            }
        } else if !Path::new(url).is_absolute()
            && !url.split_once(':').is_some_and(|(host, path)| {
                !host.is_empty()
                    && !host.contains(['/', '\\', ' '])
                    && !path.is_empty()
                    && !path.starts_with(':')
            })
        {
            return Err(invalid.into());
        }
        Ok(())
    }

    pub fn clone_into(&self, url: &str, dest: &Path) -> Result<Repo> {
        let url = url.trim();
        Self::validate_url(url)?;
        let parent = dest
            .parent()
            .filter(|p| dest.is_absolute() && p.is_dir())
            .ok_or("请填写完整目标路径，并确保父目录已存在。")?;
        if dest.file_name().is_none()
            || dest.is_symlink()
            || (dest.exists()
                && (!dest.is_dir()
                    || fs::read_dir(dest)
                        .map_err(|e| e.to_string())?
                        .next()
                        .is_some()))
        {
            return Err("目标必须是新目录或已有的空目录。".into());
        }
        let mut git = self.clone();
        git.root = parent.into();
        git.write(
            &[
                "clone",
                "--",
                url,
                dest.to_str().ok_or("目标路径编码不受支持")?,
            ],
            None,
        )?;
        git.root = dest.into();
        git.load(self.settings.scope())
            .map_err(|e| format!("已克隆到 {}，打开失败。\n{e}", dest.display()))
    }

    pub fn prepare_discard(&self, file: &File) -> Result<DiscardPlan> {
        if !file.can_discard() || !self.status()?.work.contains(file) {
            return Err("只能丢弃已跟踪的普通文件的未暂存修改。请先刷新。".into());
        }
        self.discard_snapshot(file)
    }
    fn discard_snapshot(&self, file: &File) -> Result<DiscardPlan> {
        let index = self.read(&["ls-files", "--stage", "-z", "--", &file.path])?;
        if !(index.starts_with(b"100644 ") || index.starts_with(b"100755 "))
            || index.iter().filter(|&&b| b == 0).count() != 1
        {
            return Err("不支持丢弃目录、符号链接或子模块。".into());
        }
        let content = match fs::symlink_metadata(self.root.join(&file.path)) {
            Ok(m) if m.is_file() && file.code == 'M' => {
                Some(self.text(&["hash-object", "--no-filters", "--", &file.path])?)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && file.code == 'D' => None,
            _ => return Err("文件类型或状态已变化，请刷新。".into()),
        };
        Ok(DiscardPlan {
            file: file.clone(),
            index,
            content,
        })
    }
    pub(super) fn discard(&self, now: &Status, plan: &DiscardPlan) -> Result<()> {
        if !now.work.contains(&plan.file) || self.discard_snapshot(&plan.file)? != *plan {
            return Err("文件内容或暂存区已变化，已停止丢弃。请检查最新差异。".into());
        }
        self.write(&["restore", "--worktree", "--", &plan.file.path], None)?;
        Ok(())
    }

    pub(super) fn merge(
        &self,
        now: &Status,
        source: &Reference,
        mode: super::MergeMode,
    ) -> Result<()> {
        if let Some(reason) = now.merge_blocker() {
            return Err(reason.into());
        }
        if !matches!(source.group, 0 | 2)
            || (source.group == 0 && source.name == now.head.branch)
            || !self.refs()?.contains(source)
        {
            return Err("来源分支无效或已更新，请刷新后重新选择。".into());
        }
        let mode = match mode {
            super::MergeMode::PreferFastForward => "--ff",
            super::MergeMode::FastForwardOnly => "--ff-only",
            super::MergeMode::NoFastForward => "--no-ff",
        };
        if let Err(err) = self.write(
            &[
                "merge",
                "--no-edit",
                "--no-autostash",
                "--no-overwrite-ignore",
                mode,
                "--",
                &source.key,
            ],
            None,
        ) {
            if self.status()?.head.merge.is_some() {
                return Err(format!(
                    "合并尚未完成。请右键冲突文件选择「解决冲突」，逐个处理后提交，或点击“中止合并”。\n{err}"
                ));
            }
            return Err(err);
        }
        Ok(())
    }

    pub(super) fn stash(&self, now: &Status, message: &str, scope: &StashScope) -> Result<()> {
        let untracked = match scope {
            StashScope::Staged(_) => false,
            StashScope::Selected(files) => files.iter().any(|f| f.code == '?'),
            StashScope::Work { untracked, all, .. } => *untracked || *all,
        };
        let all = matches!(scope, StashScope::Work { all: true, .. });
        if let Some(reason) = now.stash_blocker(untracked, all) {
            return Err(reason.into());
        }
        if all
            && now.clean()
            && self
                .read(&[
                    "ls-files",
                    "--others",
                    "--ignored",
                    "--exclude-standard",
                    "--directory",
                    "--no-empty-directory",
                    "-z",
                ])?
                .is_empty()
        {
            return Err("没有可贮藏的更改或被忽略的文件。".into());
        }
        let mut args = vec!["stash", "push"];
        let mut input = None;
        match scope {
            StashScope::Staged(index) => {
                if now.staged.is_empty() || *index != now.index {
                    return Err("暂存区已变化，请重新核对后贮藏。".into());
                }
                args.push("--staged");
            }
            StashScope::Selected(files) => {
                let work: std::collections::HashSet<_> = now.work.iter().collect();
                if files.is_empty()
                    || !now.staged.is_empty()
                    || files.iter().any(|f| !work.contains(f))
                {
                    return Err("所选文件或暂存区已变化，请刷新后重新选择。".into());
                }
                let mut paths = Vec::new();
                for path in checked_paths(&now.work, files)? {
                    // Stash needs its own internal magic pathspecs, so mark only user paths literal.
                    paths.extend_from_slice(b":(literal)");
                    paths.extend_from_slice(path.as_bytes());
                    paths.push(0);
                }
                args.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
                input = Some(paths);
            }
            StashScope::Work { keep_index, .. } => {
                if *keep_index {
                    args.push("--keep-index");
                }
            }
        }
        if all {
            args.push("--all");
        } else if untracked {
            args.push("--include-untracked");
        }
        if !message.trim().is_empty() {
            args.extend(["-m", message.trim()]);
        }
        self.write(&args, input)
    }
    pub(super) fn apply_stash(&self, now: &Status, entry: &Reference, index: bool) -> Result<()> {
        if !now.can_apply_stash() {
            return Err("请先提交或贮藏本地修改，再恢复贮藏。".into());
        }
        if entry.group != 3 || !self.refs()?.contains(entry) {
            return Err("贮藏列表已变化，请重新选择。".into());
        }
        let mut args = vec!["stash", "apply"];
        if index {
            args.push("--index");
        }
        // A second process can change stash@{n} between validation and execution.
        args.push(&entry.oid);
        self.write(&args, None)
            .map_err(|e| format!("未能完整恢复，原贮藏已保留。请检查文件状态及冲突。\n{e}"))?;
        Ok(())
    }
}
