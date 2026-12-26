use super::{Git, Result};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct File {
    pub code: char,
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
#[derive(Default, Debug)]
pub struct Status {
    pub head: Head,
    pub upstream: String,
    pub ahead: usize,
    pub behind: usize,
    pub staged: Vec<File>,
    pub work: Vec<File>,
    pub conflicts: usize,
    // Include index object IDs, not just names, in the commit preflight check.
    pub index: Vec<(String, String, String)>,
}

fn parse(bytes: &[u8]) -> Result<Status> {
    let raw =
        std::str::from_utf8(bytes).map_err(|_| "仓库包含无法以 UTF-8 表示的路径，已停止操作")?;
    let mut records = raw.split_terminator('\0');
    let mut s = Status::default();
    let bad = "无法解析 Git 文件状态";
    while let Some(line) = records.next() {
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
            s.work.push(File {
                code: '?',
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
            let fields: Vec<_> = line.splitn(count, ' ').collect();
            if fields.len() != count || fields[1].len() != 2 {
                return Err(bad.into());
            }
            let path = fields[count - 1];
            let old = if kind == b'2' {
                Some(records.next().ok_or(bad)?.to_owned())
            } else {
                None
            };
            if kind == b'u' {
                s.conflicts += 1;
                s.work.push(File {
                    code: 'U',
                    path: path.into(),
                    old: None,
                });
                continue;
            }
            let [x, y]: [u8; 2] = fields[1].as_bytes().try_into().map_err(|_| bad)?;
            if x != b'.' {
                s.staged.push(File {
                    code: x as char,
                    path: path.into(),
                    old: old.clone().filter(|_| matches!(x, b'R' | b'C')),
                });
                s.index
                    .push((path.into(), fields[4].into(), fields[7].into()));
            }
            if y != b'.' {
                s.work.push(File {
                    code: y as char,
                    path: path.into(),
                    old: old.filter(|_| matches!(y, b'R' | b'C')),
                });
            }
        } else if !line.starts_with('#') && !line.starts_with('!') {
            return Err(bad.into());
        }
    }
    Ok(s)
}
impl Git {
    pub fn status(&self) -> Result<Status> {
        let mut status = parse(&self.read(&[
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=all",
            "--renames",
            "-z",
        ])?)?;
        // Linked worktrees have their own MERGE_HEAD outside the checkout.
        let dir = self.root.join(".git");
        let path = if dir.is_dir() {
            dir.join("MERGE_HEAD")
        } else {
            self.root
                .join(self.text(&["rev-parse", "--git-path", "MERGE_HEAD"])?)
        };
        if let Some(git_dir) = path.parent() {
            status.head.rebasing = git_dir.join("rebase-merge").is_dir()
                || git_dir.join("rebase-apply/rebasing").is_file();
        }
        status.head.merge = match std::fs::read_to_string(path) {
            Ok(oid) => Some(oid.trim().to_owned()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("读取合并状态失败。{e}")),
        };
        Ok(status)
    }
    pub fn files(&self, oid: &str, parent: Option<&str>) -> Result<Vec<File>> {
        let mut args = vec![
            "diff-tree",
            "--no-commit-id",
            "--root",
            "-r",
            "--name-status",
            "-z",
            "-M",
            "--no-ext-diff",
            "--no-textconv",
        ];
        args.extend(parent);
        args.extend([oid, "--"]);
        let raw = self.read(&args)?;
        let mut parts = std::str::from_utf8(&raw)
            .map_err(|_| "历史文件名不是 UTF-8")?
            .split_terminator('\0');
        let mut files = Vec::new();
        let bad = "无法读取提交的文件列表";
        while let Some(status) = parts.next() {
            let code = status.chars().next().ok_or(bad)?;
            let old = if matches!(code, 'R' | 'C') {
                Some(parts.next().ok_or(bad)?.to_owned())
            } else {
                None
            };
            files.push(File {
                code,
                path: parts.next().ok_or(bad)?.into(),
                old,
            });
        }
        Ok(files)
    }
}
