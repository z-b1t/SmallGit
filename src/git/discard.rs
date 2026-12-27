use super::{File, Git, Result, Status, actions::checked_paths};
use std::{collections::BTreeSet, fs, io::ErrorKind, path::Component, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscardBatch {
    reset: bool,
    files: Vec<File>,
    staged: Vec<File>,
    index: Arc<Vec<u8>>,
    entries: Vec<u8>,
    hashes: Vec<u8>,
}

impl DiscardBatch {
    pub fn reset(&self) -> bool {
        self.reset
    }
    pub fn files(&self) -> &[File] {
        &self.files
    }
    pub fn staged(&self) -> &[File] {
        &self.staged
    }
    fn tracked(&self) -> BTreeSet<&str> {
        self.files
            .iter()
            .filter(|f| f.code != '?')
            .chain(&self.staged)
            .flat_map(|file| {
                let mut paths = Vec::new();
                file.paths(&mut paths);
                paths
            })
            .collect()
    }
}

// Keep command lines well below the Windows limit, including quoting and the executable.
fn chunks<'a>(paths: &'a [&'a str]) -> impl Iterator<Item = &'a [&'a str]> {
    let mut rest = paths;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let mut len = 0;
        let count = rest
            .iter()
            .take_while(|p| {
                len += p.len() + 3;
                len <= 12000
            })
            .count()
            .max(1);
        let (chunk, tail) = rest.split_at(count);
        rest = tail;
        Some(chunk)
    })
}

impl Git {
    pub fn prepare_batch(
        &self,
        expected: &Status,
        selected: &[File],
        reset: bool,
    ) -> Result<DiscardBatch> {
        let now = self.status()?;
        if now.head != expected.head
            || now.index != expected.index
            || now.work != expected.work
            || now.staged != expected.staged
        {
            return Err("文件列表或暂存区已变化，请刷新后重新选择。".into());
        }
        self.batch_snapshot(&now, selected, reset)
    }

    fn batch_snapshot(&self, now: &Status, selected: &[File], reset: bool) -> Result<DiscardBatch> {
        if now.conflicts > 0 || now.head.merge.is_some() || now.head.rebasing {
            return Err("请先完成合并或变基、解决冲突。".into());
        }
        let mut batch = DiscardBatch {
            reset,
            index: now.index.clone(),
            entries: Vec::new(),
            hashes: Vec::new(),
            staged: if reset {
                now.staged.clone()
            } else {
                Vec::new()
            },
            files: if reset {
                now.work.iter().filter(|f| f.code != '?').cloned().collect()
            } else {
                selected.to_vec()
            },
        };
        let work: std::collections::HashSet<_> = now.work.iter().collect();
        if (reset && now.head.oid.is_empty())
            || (batch.files.is_empty() && batch.staged.is_empty())
            || batch
                .files
                .iter()
                .any(|f| !work.contains(f) || !(f.can_discard() || f.code == '?'))
        {
            return Err("请选择可恢复的文件。重置所有需要已有提交。".into());
        }
        checked_paths(&now.work, &batch.files)?;
        let tracked = batch.tracked();
        let mut names = tracked.clone();
        names.extend(
            batch
                .files
                .iter()
                .filter(|f| f.code == '?')
                .map(|f| f.path.as_str()),
        );
        let mut present = Vec::new();
        let absent: BTreeSet<_> = batch
            .staged
            .iter()
            .chain(&batch.files)
            .filter_map(|f| match f.code {
                'D' => Some(f.path.as_str()),
                'R' => f.old.as_deref(),
                _ => None,
            })
            .collect();
        for &name in &names {
            let path = std::path::Path::new(name);
            if path
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
            {
                return Err("文件路径无效。".into());
            }
            let full = self.root.join(path);
            match fs::symlink_metadata(&full) {
                Ok(meta) if meta.is_file() && !absent.contains(name) => present.push(name),
                Err(e) if e.kind() == ErrorKind::NotFound && absent.contains(name) => (),
                _ => {
                    return Err(format!(
                        "「{name}」不是预期的普通文件或已被替换，已停止丢弃。"
                    ));
                }
            }
        }
        let tracked: Vec<_> = tracked.into_iter().collect();
        let mut index_entries = Vec::new();
        let mut hashes = Vec::new();
        for chunk in chunks(&tracked) {
            let mut args = vec!["ls-files", "--stage", "-z", "--"];
            args.extend_from_slice(chunk);
            let entries = self.read(&args)?;
            if entries.split(|b| *b == 0).any(|entry| {
                !entry.is_empty()
                    && !entry.starts_with(b"100644 ")
                    && !entry.starts_with(b"100755 ")
            }) {
                return Err("不支持丢弃符号链接或子模块。".into());
            }
            index_entries.extend(entries);
        }
        for chunk in chunks(&present) {
            let mut args = vec!["hash-object", "--no-filters", "--"];
            args.extend_from_slice(chunk);
            hashes.extend(self.read(&args)?);
        }
        batch.entries = index_entries;
        batch.hashes = hashes;
        Ok(batch)
    }

    pub(super) fn discard_batch(&self, now: &Status, plan: &DiscardBatch) -> Result<()> {
        if self.batch_snapshot(now, &plan.files, plan.reset)? != *plan {
            return Err("文件内容或暂存区已变化，已停止丢弃，请重新核对。".into());
        }
        let paths = plan.tracked();
        if !paths.is_empty() {
            let mut input = Vec::new();
            for path in paths {
                input.extend_from_slice(path.as_bytes());
                input.push(0);
            }
            let mut args = vec![
                "restore",
                "--worktree",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ];
            if plan.reset {
                args.extend(["--source=HEAD", "--staged"]);
            }
            self.write(&args, Some(input))?;
        }
        // Never use clean -fd. Only explicitly checked, individually verified files are removed.
        for file in plan.files.iter().filter(|f| f.code == '?') {
            fs::remove_file(self.root.join(&file.path))
                .map_err(|e| format!("无法移除「{}」。{e}", file.path))?;
        }
        Ok(())
    }
}
