use super::{File, Git, Head, Result, Status, actions::checked_paths};
use std::{fs, io::ErrorKind, path::Component};

mod preview;
pub use preview::{ConflictPreview, Resolution};

const CHANGED: &str = "冲突记录、暂存区或工作区文件已变化，请刷新后重新核对。";
const UNSUPPORTED: &str =
    "仅支持普通文件的内容冲突或单方删除。目录、符号链接、子模块和复杂冲突请用 Git 处理。";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictOp {
    Ours,
    Theirs,
    Remerge,
    Resolve,
    Unresolve,
}

impl ConflictOp {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ours => "使用 我的版本 解决冲突",
            Self::Theirs => "使用 他人版本 解决冲突",
            Self::Remerge => "重新合并",
            Self::Resolve => "标记为已解决",
            Self::Unresolve => "标记为未解决",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    mode: String,
    oid: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stages([Option<Entry>; 3]);

impl Stages {
    pub(super) fn porcelain(fields: &[&str; 11]) -> Self {
        Self(std::array::from_fn(|i| {
            let mode = fields[3 + i];
            (mode != "000000").then(|| Entry {
                mode: mode.into(),
                oid: fields[7 + i].into(),
            })
        }))
    }

    pub fn supported(&self) -> bool {
        self.0.iter().flatten().count() >= 2
            && self.0.iter().flatten().all(|e| {
                matches!(e.mode.as_str(), "100644" | "100755")
                    && matches!(e.oid.len(), 40 | 64)
                    && e.oid.bytes().all(|b| b.is_ascii_hexdigit())
            })
    }

    pub fn both_sides(&self) -> bool {
        self.0[1].is_some() && self.0[2].is_some()
    }

    pub fn deleted_side(&self) -> Option<ConflictOp> {
        match (&self.0[1], &self.0[2]) {
            (None, Some(_)) => Some(ConflictOp::Ours),
            (Some(_), None) => Some(ConflictOp::Theirs),
            _ => None,
        }
    }

    pub fn objects(&self) -> [Option<String>; 3] {
        self.0.each_ref().map(|e| e.as_ref().map(|e| e.oid.clone()))
    }

    fn records(&self, path: &str) -> String {
        let mut records = String::new();
        for (i, entry) in self.0.iter().enumerate() {
            if let Some(Entry { mode, oid }) = entry {
                records.push_str(&format!("{mode} {oid} {}\t{path}\0", i + 1));
            }
        }
        records
    }
}

impl Status {
    fn stages(&self, path: &str, op: ConflictOp) -> Result<&Stages> {
        if op == ConflictOp::Unresolve {
            self.resolved
                .get(path)
                .ok_or_else(|| "没有可恢复的冲突记录，请刷新。".into())
        } else {
            self.unmerged.get(path).ok_or_else(|| CHANGED.into())
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictPlan {
    head: Head,
    path: String,
    op: ConflictOp,
    stages: Stages,
    index: String,
    work: Option<(String, fs::Permissions)>,
}

impl ConflictPlan {
    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn op(&self) -> ConflictOp {
        self.op
    }
    pub fn deletes(&self) -> bool {
        match self.op {
            ConflictOp::Ours => self.stages.0[1].is_none(),
            ConflictOp::Theirs => self.stages.0[2].is_none(),
            ConflictOp::Resolve => self.work.is_none(),
            _ => false,
        }
    }
}

impl Git {
    pub(super) fn read_resolutions(&self, status: &mut Status, budget: usize) -> Result<()> {
        let data = self.read(&["ls-files", "--resolve-undo", "-z"])?;
        if data.len() > budget {
            return Err(super::PRELOAD_FULL.into());
        }
        let records = std::str::from_utf8(&data).map_err(|_| "冲突路径编码无效")?;
        for record in records.split_terminator('\0') {
            let (meta, path) = record.split_once('\t').ok_or(CHANGED)?;
            if status.unmerged.contains_key(path) {
                continue;
            }
            let mut parts = meta.split(' ');
            let mode = parts.next().ok_or(CHANGED)?;
            let oid = parts.next().ok_or(CHANGED)?;
            let i = match parts.next() {
                Some("1") => 0,
                Some("2") => 1,
                Some("3") => 2,
                _ => return Err(CHANGED.into()),
            };
            status.resolved.entry(path.into()).or_default().0[i] = Some(Entry {
                mode: mode.into(),
                oid: oid.into(),
            });
        }
        status.resolved.retain(|_, stages| stages.supported());
        Ok(())
    }

    pub fn prepare_conflict(
        &self,
        expected: &Status,
        path: &str,
        op: ConflictOp,
    ) -> Result<ConflictPlan> {
        let now = self.status()?;
        if now.head != expected.head
            || now.stages(path, op)? != expected.stages(path, op)?
            || (op == ConflictOp::Unresolve && now.index != expected.index)
        {
            return Err(CHANGED.into());
        }
        self.conflict_snapshot(&now, path, op)
    }

    fn conflict_snapshot(&self, now: &Status, path: &str, op: ConflictOp) -> Result<ConflictPlan> {
        let stages = now.stages(path, op)?;
        if !stages.supported() {
            return Err(UNSUPPORTED.into());
        }
        let target = File {
            submodule: false,
            code: 'U',
            path: path.into(),
            old: None,
        };
        for files in [&now.work, &now.staged] {
            checked_paths(files, std::slice::from_ref(&target))?;
        }
        // Never follow a symlink or junction at any depth, including when
        // the chosen side is absent and the operation will delete a file.
        let mut full = self.root.clone();
        let mut components = std::path::Path::new(path).components().peekable();
        let mut permissions = None;
        while let Some(component) = components.next() {
            let Component::Normal(part) = component else {
                return Err(UNSUPPORTED.into());
            };
            full.push(part);
            let meta = match fs::symlink_metadata(&full) {
                Ok(meta) => meta,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => return Err(err.to_string()),
            };
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 {
                    return Err(UNSUPPORTED.into());
                }
            }
            match (components.peek(), meta.file_type()) {
                (Some(_), kind) if kind.is_dir() => (),
                (None, kind) if kind.is_file() => permissions = Some(meta.permissions()),
                _ => return Err(UNSUPPORTED.into()),
            }
        }
        let ids: Vec<_> = stages.objects().into_iter().flatten().collect();
        if op == ConflictOp::Remerge {
            if !stages.both_sides() {
                return Err("单方删除没有可重新合并的两份内容。".into());
            }
            let attr = self.text(&["check-attr", "-z", "merge", "--", path])?;
            if !matches!(
                attr.split_terminator('\0').last(),
                Some("unspecified" | "set" | "text")
            ) {
                return Err("该文件禁用了文本合并或使用自定义合并驱动，请用外部工具处理。".into());
            }
            for oid in &ids {
                if self.read(&["cat-file", "blob", oid])?.contains(&0) {
                    return Err("二进制文件无法重新合并，请选择一方或使用外部工具。".into());
                }
            }
        } else if op == ConflictOp::Unresolve {
            self.check_blobs(&ids)
                .map_err(|_| "原冲突对象不可用，无法恢复。")?;
        }

        let index = self.text(&["ls-files", "--stage", "-z", "--", path])?;
        if op == ConflictOp::Unresolve {
            // A resolved deletion legitimately has no stage-zero entry.
            if !index.is_empty()
                && (!(index.starts_with("100644 ") || index.starts_with("100755 "))
                    || index.split_once('\t').is_none_or(|(meta, name)| {
                        !meta.ends_with(" 0") || name.strip_suffix('\0') != Some(path)
                    }))
            {
                return Err(UNSUPPORTED.into());
            }
        } else if index != stages.records(path) {
            return Err(CHANGED.into());
        }
        let work = permissions
            .map(|p| {
                self.text(&["hash-object", "--no-filters", "--", path])
                    .map(|oid| (oid, p))
            })
            .transpose()?;
        Ok(ConflictPlan {
            head: now.head.clone(),
            path: path.into(),
            op,
            stages: stages.clone(),
            index,
            work,
        })
    }

    pub(super) fn resolve_conflict(&self, now: &Status, plan: &ConflictPlan) -> Result<()> {
        let path = plan.path();
        if self.conflict_snapshot(now, path, plan.op)? != *plan {
            return Err(CHANGED.into());
        }
        match plan.op {
            ConflictOp::Resolve => {
                if plan.work.is_some() && plan.stages.both_sides() {
                    self.check_markers(path)?;
                }
                self.write(&["add", "-A", "--", path], None)
            }
            ConflictOp::Ours | ConflictOp::Theirs => {
                let (side, flag) = if plan.op == ConflictOp::Ours {
                    (1, "--ours")
                } else {
                    (2, "--theirs")
                };
                let Some(Entry { mode, oid }) = &plan.stages.0[side] else {
                    return self.write(&["rm", "-f", "--", path], None);
                };
                self.write(&["restore", "--worktree", flag, "--", path], None)?;
                // Preserve the exact stage's mode and blob, even with core.fileMode=false.
                self.write(
                    &["update-index", "-z", "--index-info"],
                    Some(format!("{mode} {oid}\t{path}\0").into_bytes()),
                )
            }
            ConflictOp::Remerge => self.write(
                &[
                    "-c",
                    "merge.default=text",
                    "restore",
                    "--merge",
                    "--worktree",
                    "--",
                    path,
                ],
                None,
            ),
            ConflictOp::Unresolve => {
                // Replace exactly one index entry in a single Git transaction.
                // --unresolve can fall back to HEAD/MERGE_HEAD, which loses the
                // base and cannot faithfully restore a resolved deletion.
                let zero = "0".repeat(plan.head.oid.len());
                let input = format!("0 {zero}\t{path}\0{}", plan.stages.records(path));
                self.write(
                    &["update-index", "-z", "--index-info"],
                    Some(input.into_bytes()),
                )
            }
        }
    }
}
