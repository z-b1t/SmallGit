use super::{File, Git, Result, process::PATCH_LIMIT};
use std::sync::Arc;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HunkOp {
    Stage,
    Unstage,
    Discard,
}
#[derive(Clone, Debug)]
pub struct Hunk {
    pub file: File,
    pub number: usize,
    range: (usize, usize),
    raw: Arc<[u8]>,
}
impl Hunk {
    pub fn label(&self) -> String {
        let (first, end) = self.range;
        format!("块 {} · 行 {first}–{end}", self.number)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Work,
    Index,
    History { oid: String, parent: Option<String> },
}
#[derive(Default)]
pub struct Patch {
    raw: Option<Arc<[u8]>>,
    pub headers: Vec<usize>,
    pub lines: Vec<Line>,
    pub note: String,
    pub adds: usize,
    pub dels: usize,
}
pub struct Line {
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub kind: char,
    pub text: String,
}
impl Patch {
    pub fn hunk(&self, file: &File, number: usize) -> Option<Hunk> {
        let line = self.lines.get(*self.headers.get(number.checked_sub(1)?)?)?;
        let range = line.text.split_whitespace().nth(2)?.strip_prefix('+')?;
        let (start, len) = range.split_once(',').unwrap_or((range, "1"));
        let first = start.parse::<usize>().ok()?;
        let end = first.saturating_add(len.parse::<usize>().ok()?.saturating_sub(1));
        Some(Hunk {
            range: (first, end),
            file: file.clone(),
            number,
            raw: self.raw.clone()?,
        })
    }
    pub fn note(s: &str) -> Self {
        Self {
            note: s.into(),
            ..Default::default()
        }
    }
    pub fn parse(bytes: &[u8]) -> Self {
        if bytes.len() > PATCH_LIMIT {
            return Self::note("差异超过 2 MiB，已停止预览。");
        }
        let s = String::from_utf8_lossy(bytes);
        let mut patch = Self::default();
        let mut counters = None;
        let mut metadata = Vec::new();
        for raw in s.lines() {
            if raw.len() > 16384 || patch.lines.len() >= 20000 {
                return Self::note("差异行过长或超过 20,000 行，已停止预览。");
            }
            if raw.starts_with("@@ ") {
                patch.headers.push(patch.lines.len());
                let mut ranges = raw.split_whitespace().skip(1);
                let mut position = || {
                    ranges
                        .next()?
                        .get(1..)?
                        .split(',')
                        .next()?
                        .parse::<usize>()
                        .ok()
                };
                let (Some(old), Some(new)) = (position(), position()) else {
                    return Self::note("无法解析差异行号");
                };
                counters = Some((old, new));
                patch.lines.push(Line {
                    old: None,
                    new: None,
                    kind: '@',
                    text: raw.into(),
                });
            } else if raw.starts_with("diff --git ") {
                counters = None;
            } else if let Some((old, new)) = &mut counters {
                let kind = raw.chars().next().unwrap_or(' ');
                if !matches!(kind, '+' | '-' | ' ' | '\\') {
                    continue;
                }
                let left = matches!(kind, '-' | ' ').then_some(*old);
                let right = matches!(kind, '+' | ' ').then_some(*new);
                patch.adds += usize::from(kind == '+');
                patch.dels += usize::from(kind == '-');
                patch.lines.push(Line {
                    old: left,
                    new: right,
                    kind,
                    text: raw.get(1..).unwrap_or_default().replace('\t', "    "),
                });
                *old += usize::from(left.is_some());
                *new += usize::from(right.is_some());
            } else if raw.starts_with("Binary files ") || raw.starts_with("GIT binary patch") {
                return Self::note("二进制文件已更改，无法显示文本差异。");
            } else if raw.starts_with("rename ")
                || raw.contains(" mode ")
                || raw.starts_with("similarity ")
            {
                metadata.push(raw);
            }
        }
        if patch.lines.is_empty() {
            patch.note = if metadata.is_empty() {
                "没有可显示的文本差异，文件可能为空或仅属性发生变化。".into()
            } else {
                metadata.join("\n")
            };
        }
        patch
    }
}

impl Git {
    pub fn patch(&self, src: &Source, file: &File) -> Result<Patch> {
        if file.code == 'U' {
            return Ok(Patch::note(
                "文件存在合并冲突。请在外部编辑器中解决后刷新并暂存。",
            ));
        }
        let untracked = matches!(src, Source::Work) && file.code == '?';
        if matches!(src, Source::Work)
            && let Ok(meta) = self.root.join(&file.path).symlink_metadata()
        {
            if meta.is_dir() {
                return Ok(Patch::note("子模块或嵌套仓库，仅显示状态。"));
            }
            if meta.len() > 8 * 1024 * 1024 {
                return Ok(Patch::note("工作区文件超过 8 MiB，已跳过预览。"));
            }
        }
        let mut args = vec![
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--unified=3",
            "--no-relative",
            "--src-prefix=a/",
            "--dst-prefix=b/",
        ];
        match src {
            Source::Work if untracked => {
                args.push("--no-index");
            }
            Source::Work => (),
            Source::Index => args.push("--cached"),
            Source::History { oid, parent } => {
                if let Some(base) = parent {
                    args.extend(["-M", base, oid]);
                } else {
                    args[0] = "diff-tree";
                    args.extend(["--root", "--no-commit-id", "-r", "-p", oid]);
                }
            }
        }
        args.push("--");
        if untracked {
            args.push("/dev/null");
        }
        file.paths(&mut args);
        let bytes = self.run(&args, None, PATCH_LIMIT, untracked)?;
        let mut patch = Patch::parse(&bytes);
        if file.code == 'M'
            && !matches!(src, Source::History { .. })
            && !patch.headers.is_empty()
            && let Ok(text) = std::str::from_utf8(&bytes)
            && text.lines().nth(1).is_some_and(|s| {
                s.starts_with("index ") && (s.ends_with(" 100644") || s.ends_with(" 100755"))
            })
        {
            patch.raw = Some(bytes.into());
        }
        Ok(patch)
    }
    pub(super) fn apply_hunk(&self, op: HunkOp, hunk: &Hunk) -> Result<()> {
        let src = if op == HunkOp::Unstage {
            Source::Index
        } else {
            Source::Work
        };
        let now = self.patch(&src, &hunk.file)?;
        if now.raw.as_deref() != Some(&hunk.raw) {
            return Err("差异已变化，请刷新并重新选择区块。".into());
        }
        // Keep original bytes (including tabs, CRLF and missing-newline markers).
        let mut part = Vec::new();
        let mut n = 0;
        for line in hunk.raw.split_inclusive(|&c| c == b'\n') {
            if line.starts_with(b"@@ ") {
                n += 1;
            }
            if n == 0 || n == hunk.number {
                part.extend_from_slice(line);
            }
        }
        if hunk.number == 0 || n < hunk.number {
            return Err("未找到区块。".into());
        }
        let mut args = vec!["apply", "--whitespace=nowarn"];
        if op != HunkOp::Discard {
            args.push("--cached");
        }
        if op != HunkOp::Stage {
            args.push("--reverse");
        }
        args.push("-");
        self.run(&args, Some(&part), 1024 * 1024, false)?;
        Ok(())
    }
}
