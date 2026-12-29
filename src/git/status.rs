use super::{Git, Result, Stages, blob::preview::Hints};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct File {
    pub code: char,
    pub submodule: bool,
    pub path: String,
    pub old: Option<String>,
}
impl File {
    pub fn label(&self) -> String {
        if let Some(old) = &self.old {
            format!("{old} → {}", self.path)
        } else {
            self.path.clone()
        }
    }
    pub fn search_label(&self) -> String {
        if self.old.is_none() {
            self.path.to_lowercase()
        } else {
            self.label().to_lowercase()
        }
    }
    pub fn paths<'a>(&'a self, args: &mut Vec<&'a str>) {
        if self.code == 'R'
            && let Some(old) = &self.old
        {
            args.push(old);
        }
        args.push(&self.path);
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Head {
    pub branch: String,
    pub oid: String,
    pub merge: Option<String>,
    pub rebasing: bool,
}
impl Head {
    pub fn label(&self) -> String {
        if self.branch.is_empty() {
            format!("分离 HEAD · {}", super::short(&self.oid))
        } else {
            self.branch.clone()
        }
    }
}
#[derive(Clone, Default, Debug)]
pub struct Status {
    pub head: Head,
    pub index_lock: Option<super::IndexLock>,
    pub upstream: String,
    pub ahead: usize,
    pub behind: usize,
    pub staged: Vec<File>,
    pub work: Vec<File>,
    pub conflicts: usize,
    pub unmerged: BTreeMap<String, Stages>,
    pub resolved: BTreeMap<String, Stages>,
    pub changes: usize,
    pub untracked: usize,
    // Include index object IDs, not just names, in the commit preflight check.
    pub index: Arc<Vec<u8>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct StatusSummary {
    pub branch: String,
    pub detached: bool,
    pub changes: usize,
    pub untracked: usize,
    pub ahead: usize,
    pub behind: usize,
}
impl StatusSummary {
    pub fn from_status(status: &Status) -> Self {
        Self {
            branch: status.head.label(),
            detached: status.head.branch.is_empty(),
            changes: status.changes,
            untracked: status.untracked,
            ahead: status.ahead,
            behind: status.behind,
        }
    }
}

const BAD: &str = "无法解析 Git 文件状态";
const ENCODING: &str = "仓库包含无法以 UTF-8 表示的路径，已停止操作";

// Consume only complete NUL-terminated records. Bound a single malformed
// field without imposing the generic command limit on the whole repository.
pub(super) fn record(reader: &mut impl BufRead, buf: &mut Vec<u8>) -> Result<bool> {
    buf.clear();
    let n = reader
        .take(1024 * 1024)
        .read_until(0, buf)
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Ok(false);
    }
    if buf.pop() != Some(0) {
        return Err(BAD.into());
    }
    Ok(true)
}

fn parse(
    mut reader: impl BufRead,
    budget: usize,
    summary_only: bool,
    hints: &mut Hints,
) -> Result<Status> {
    let mut s = Status::default();
    let mut buf = Vec::new();
    let mut old_path = Vec::new();
    let mut index = Vec::new();
    let mut bytes = 0;
    while record(&mut reader, &mut buf)? {
        let line = std::str::from_utf8(&buf).map_err(|_| ENCODING)?;
        // Budget foreground and background reads separately. Never install
        // a partial snapshot or use incomplete data for a write preflight.
        bytes += buf.len() + 128;
        if bytes > budget {
            return Err(super::PRELOAD_FULL.into());
        }
        if let Some(value) = line.strip_prefix("# branch.head ") {
            if value != "(detached)" {
                s.head.branch = value.into();
            }
        } else if let Some(value) = line.strip_prefix("# branch.oid ") {
            if value != "(initial)" {
                s.head.oid = value.into();
            }
        } else if let Some(value) = line.strip_prefix("# branch.upstream ") {
            s.upstream = value.into();
        } else if let Some(value) = line.strip_prefix("# branch.ab ") {
            if let Some((a, b)) = value.split_once(" -") {
                s.ahead = a.trim_start_matches('+').parse().unwrap_or(0);
                s.behind = b.parse().unwrap_or(0);
            }
        } else if let Some(path) = line.strip_prefix("? ") {
            s.untracked += 1;
            if summary_only {
                continue;
            }
            s.work.push(File {
                code: '?',
                submodule: path.ends_with('/'),
                path: path.into(),
                old: None,
            });
        } else if let Some('1' | '2' | 'u') = line.chars().next() {
            let kind = line.as_bytes()[0];
            let count = match kind {
                b'1' => 9,
                b'2' => 10,
                _ => 11,
            };
            let mut fields = [""; 11];
            let mut parts = line.splitn(count, ' ');
            for slot in &mut fields[..count] {
                *slot = parts.next().ok_or(BAD)?;
            }
            let path = fields[count - 1];
            let old = if kind == b'2' {
                if !record(&mut reader, &mut old_path)? {
                    return Err(BAD.into());
                }
                bytes += old_path.len();
                Some(std::str::from_utf8(&old_path).map_err(|_| ENCODING)?)
            } else {
                None
            };
            // Porcelain v2 emits one record even if both sides changed.
            s.changes += 1;
            if summary_only {
                continue;
            }
            if kind == b'u' {
                s.conflicts += 1;
                s.unmerged.insert(path.into(), Stages::porcelain(&fields));
                s.work.push(File {
                    code: 'U',
                    submodule: fields[2].starts_with('S'),
                    path: path.into(),
                    old: None,
                });
                continue;
            }
            let [x, y]: [u8; 2] = fields[1].as_bytes().try_into().map_err(|_| BAD)?;
            if x != b'.' {
                // The index snapshot retains another path plus mode and OID.
                bytes += path.len() + fields[4].len() + fields[7].len() + 3;
                if y != b'.' {
                    bytes += 128 + path.len();
                }
            }
            if bytes > budget {
                return Err(super::PRELOAD_FULL.into());
            }
            // In ordinary porcelain-v2 records hH and hI are full object IDs.
            if budget == usize::MAX && !hints.full() {
                if matches!(fields[4], "100644" | "100755") {
                    hints.index(
                        if y == b'R' { old.unwrap_or(path) } else { path },
                        fields[7],
                    );
                }
                if x != b'.' && matches!(fields[3], "100644" | "100755") {
                    hints.commit(&s.head.oid, old.unwrap_or(path), fields[6]);
                }
            }
            if x != b'.' {
                s.staged.push(File {
                    code: x as char,
                    submodule: fields[3] == "160000" || fields[4] == "160000",
                    path: path.into(),
                    old: old.filter(|_| matches!(x, b'R' | b'C')).map(str::to_owned),
                });
                // Compact, exact snapshot. Fields cannot contain NUL. Sharing
                // the immutable bytes avoids cloning every path on submit.
                for field in [path, fields[4], fields[7]] {
                    index.extend_from_slice(field.as_bytes());
                    index.push(0);
                }
            }
            if y != b'.' {
                s.work.push(File {
                    code: y as char,
                    submodule: fields[4] == "160000" || fields[5] == "160000",
                    path: path.into(),
                    old: old.filter(|_| matches!(y, b'R' | b'C')).map(str::to_owned),
                });
            }
        } else if !line.starts_with('#') && !line.starts_with('!') {
            return Err(BAD.into());
        }
    }
    // A list just past a power of two may otherwise retain almost an
    // entire extra snapshot when the repository stays open.
    for files in [&mut s.work, &mut s.staged] {
        if files.capacity() - files.len() > 2048 {
            files.shrink_to_fit();
        }
    }
    index.shrink_to_fit();
    s.index = Arc::new(index);
    Ok(s)
}
impl Git {
    pub fn status(&self) -> Result<Status> {
        self.status_with_budget(usize::MAX)
    }

    pub(super) fn status_with_budget(&self, budget: usize) -> Result<Status> {
        let mut status = self.scan_status(budget, false, &[])?;
        let dir = self.read_markers(&mut status.head)?;
        status.index_lock = super::IndexLock::inspect(dir.join("index.lock"));
        // Git can retain resolve-undo even after the merge commit. Never
        // present that stale record as a conflict on an ordinary file.
        if status.head.merge.is_some() || status.head.rebasing {
            self.read_resolutions(&mut status, budget)?;
        }
        Ok(status)
    }

    pub fn summary(&self) -> Result<StatusSummary> {
        self.scan_status(usize::MAX, true, &[])
            .map(|s| StatusSummary::from_status(&s))
    }

    pub(super) fn preflight(&self, options: &[&str]) -> Result<Status> {
        let mut status = self.scan_status(usize::MAX, false, options)?;
        self.read_markers(&mut status.head)?;
        Ok(status)
    }

    fn scan_status(&self, budget: usize, summary_only: bool, options: &[&str]) -> Result<Status> {
        let mut hints = if !summary_only && budget == usize::MAX && options.is_empty() {
            Hints::status(self)
        } else {
            Hints::default()
        };
        let mut args = vec!["status", "--porcelain=v2", "--branch", "--renames", "-z"];
        match options.is_empty() {
            true => args.extend([
                "--ahead-behind",
                "--untracked-files=all",
                "--ignore-submodules=dirty",
            ]),
            false => {
                args.push("--no-ahead-behind");
                args.extend_from_slice(options);
            }
        }
        let (status, hints) = self.stream(&args, move |pipe| {
            let status = parse(
                BufReader::with_capacity(64 * 1024, pipe),
                budget,
                summary_only,
                &mut hints,
            )?;
            Ok((status, hints))
        })?;
        hints.install(self);
        Ok(status)
    }

    pub(super) fn read_markers(&self, head: &mut Head) -> Result<std::path::PathBuf> {
        let dir = self.root.join(".git");
        let dir = match dir.is_dir() {
            true => dir,
            false => self.text(&["rev-parse", "--absolute-git-dir"])?.into(),
        };
        head.rebasing =
            dir.join("rebase-merge").is_dir() || dir.join("rebase-apply/rebasing").is_file();
        head.merge = match std::fs::read_to_string(dir.join("MERGE_HEAD")) {
            Ok(oid) => Some(oid.trim().to_owned()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("读取合并状态失败。{e}")),
        };
        Ok(dir)
    }
    pub fn files(&self, oid: &str, parent: Option<&str>) -> Result<Vec<File>> {
        // Full IDs cost about 96 extra bytes per changed path. Use the index
        // length as a cheap estimate of repository scale, never as a limit
        // on how many changes can be returned.
        let with_ids = self.settings.git_path.is_empty()
            && oid.len() == 40
            && self
                .root
                .join(".git/index")
                .metadata()
                .is_ok_and(|m| m.len() <= 2 * 1024 * 1024);
        let mut args = vec![
            "diff-tree",
            "--no-commit-id",
            "--root",
            "-r",
            "-z",
            "-M",
            "--no-ext-diff",
            "--no-textconv",
        ];
        args.push("--raw");
        args.push(match with_ids {
            true => "--no-abbrev",
            false => "--abbrev=7",
        });
        args.extend(parent);
        args.extend([oid, "--"]);
        let commit = oid.to_owned();
        let base = parent.map(str::to_owned);
        let (files, hints) = self.stream(&args, move |pipe| {
            let mut hints = Hints::default();
            let mut reader = BufReader::with_capacity(64 * 1024, pipe);
            let mut buf = Vec::new();
            let mut files = Vec::new();
            let mut header = Vec::new();
            while record(&mut reader, &mut header)? {
                let raw = std::str::from_utf8(&header).map_err(|_| BAD)?;
                let (meta, status) = raw.rsplit_once(' ').ok_or(BAD)?;
                let code = status.chars().next().ok_or(BAD)?;
                let mut fields = meta.split(' ');
                let before_mode = fields.next().ok_or(BAD)?;
                let after_mode = fields.next().ok_or(BAD)?;
                let submodule = before_mode == ":160000" || after_mode == "160000";
                let mut path = || {
                    if !record(&mut reader, &mut buf)? {
                        return Err(BAD.to_owned());
                    }
                    Ok(std::str::from_utf8(&buf).map_err(|_| ENCODING)?.to_owned())
                };
                let old = matches!(code, 'R' | 'C').then(&mut path).transpose()?;
                let path = path()?;
                if with_ids && !submodule && !hints.full() {
                    let before = fields.next().ok_or(BAD)?;
                    let after = fields.next().ok_or(BAD)?;
                    if let Some(parent) = &base {
                        hints.commit(parent, old.as_deref().unwrap_or(&path), before);
                    }
                    hints.commit(&commit, &path, after);
                }
                files.push(File {
                    code,
                    path,
                    old,
                    submodule,
                });
            }
            Ok((files, hints))
        })?;
        hints.install(self);
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_records_and_missing_rename_sources_are_rejected() {
        for data in [
            b"? ok\0? partial".as_slice(),
            b"2 R. N... 100644 100644 100644 a b R100 new\0",
            b"? \xff\0",
        ] {
            assert!(parse(data, usize::MAX, false, &mut Hints::default()).is_err());
        }
        assert!(parse(b"? a\0? b\0".as_slice(), 180, false, &mut Hints::default()).is_err());
    }
}
