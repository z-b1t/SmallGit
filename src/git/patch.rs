use super::{File, Git, Result, Status, process::PATCH_LIMIT};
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
    old: Span,
    new: Span,
    raw: Arc<[u8]>,
}
#[derive(Clone, Copy, Debug)]
struct Span {
    start: usize,
    count: usize,
}
fn spans(header: &str) -> Option<(Span, Span)> {
    let mut fields = header.strip_prefix("@@ ")?.split_whitespace();
    let mut read = |sign: char| {
        let range = fields.next()?.strip_prefix(sign)?;
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        Some(Span {
            start: start.parse().ok()?,
            count: count.parse().ok()?,
        })
    };
    Some((read('-')?, read('+')?))
}
impl Hunk {
    pub fn label(&self) -> String {
        // For a deletion Git reports +0,0. Show the range of the removed lines.
        let span = if self.new.count == 0 {
            self.old
        } else {
            self.new
        };
        let first = span.start;
        let end = first.saturating_add(span.count.saturating_sub(1));
        format!("块 {} · 行 {first}–{end}", self.number)
    }
    fn isolated_patch(&self, op: HunkOp) -> Vec<u8> {
        let mut part = Vec::new();
        let mut n = 0;
        for line in self.raw.split_inclusive(|&c| c == b'\n') {
            if line.starts_with(b"@@ ") {
                n += 1;
                if n > self.number {
                    break;
                }
                if n == self.number && n > 1 && self.old.start != self.new.start {
                    // git apply searches from the destination line. Earlier hunks are
                    // absent, so anchor both sides to the actual input file. Otherwise
                    // repeated context may silently match a different occurrence.
                    let start = if op == HunkOp::Stage {
                        self.old.start
                    } else {
                        self.new.start
                    };
                    part.extend_from_slice(
                        format!(
                            "@@ -{start},{} +{start},{} @@\n",
                            self.old.count, self.new.count
                        )
                        .as_bytes(),
                    );
                    continue;
                }
            }
            if n == 0 || n == self.number {
                part.extend_from_slice(line);
            }
        }
        part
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
    pub max_width: usize,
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
        let (old, new) = spans(&line.text)?;
        Some(Hunk {
            old,
            new,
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
                patch.max_width = patch.max_width.max(raw.chars().count());
                patch.headers.push(patch.lines.len());
                let Some((old, new)) = spans(raw) else {
                    return Self::note("无法解析差异行号");
                };
                counters = Some((old.start, new.start));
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
                let body = raw.get(1..).unwrap_or_default();
                let text = if body.contains('\t') {
                    body.replace('\t', "    ")
                } else {
                    body.to_owned()
                };
                // UTF-8 byte length is an upper bound on the character count.
                if text.len() > patch.max_width {
                    patch.max_width = patch.max_width.max(text.chars().count());
                }
                patch.lines.push(Line {
                    old: left,
                    new: right,
                    kind,
                    text,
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
                "文件存在合并冲突。右键选择「解决冲突」，或手工处理后点击 + 标记已解决。",
            ));
        }
        let untracked = matches!(src, Source::Work) && file.code == '?';
        if matches!(src, Source::Work)
            && let Ok(meta) = self.root.join(&file.path).symlink_metadata()
        {
            if meta.is_dir() {
                if !file.submodule || !self.root.join(&file.path).join(".git").exists() {
                    return Ok(Patch::note("嵌套仓库或目录，请在仓库内处理。"));
                }
                let changes = self.text(&["-C", &file.path, "status", "--short"])?;
                if untracked {
                    return Ok(Patch::note(&changes));
                }
                let diff = self.text(&[
                    "diff",
                    "--no-ext-diff",
                    "--submodule=short",
                    "--ignore-submodules=none",
                    "--",
                    &file.path,
                ])?;
                return Ok(Patch::note(&format!("{diff}\n{changes}")));
            }
            if meta.len() > super::blob::PREVIEW_BYTES {
                return Ok(Patch::note("工作区文件超过 8 MiB，已跳过预览。"));
            }
        }
        // The old side may be huge even when the current file is tiny
        // or gone. Limit the objects before Git expands either side.
        if !file.submodule && self.preview_too_large(src, file)? {
            return Ok(Patch::note("Git 文件版本超过 8 MiB，已跳过预览。"));
        }
        let context = format!("--unified={}", self.settings.context);
        let mut args = vec![
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            &context,
            "--no-relative",
            "--src-prefix=a/",
            "--dst-prefix=b/",
        ];
        if file.submodule {
            args.extend(["--submodule=short", "--ignore-submodules=none"]);
        }
        if self.settings.ignore_space {
            args.push("--ignore-all-space");
        }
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
        // Filtered context can differ from the real content. Never apply it.
        if !self.settings.ignore_space
            && !matches!(src, Source::History { .. })
            && file.old.is_none()
            && !patch.headers.is_empty()
            && let Ok(text) = std::str::from_utf8(&bytes)
            && !text.contains("\ndiff --git ")
            && let Some(header) = text.lines().nth(1)
            && (header.ends_with(" 100644") || header.ends_with(" 100755"))
            && match file.code {
                'M' => header.starts_with("index "),
                '?' | 'A' => header.starts_with("new file mode ") && patch.headers.len() == 1,
                'D' => header.starts_with("deleted file mode ") && patch.headers.len() == 1,
                _ => false,
            }
        {
            patch.raw = Some(bytes.into());
        }
        Ok(patch)
    }
    pub(super) fn apply_hunk(&self, status: &Status, op: HunkOp, hunk: &Hunk) -> Result<()> {
        if op == HunkOp::Discard && !hunk.file.can_discard() {
            return Err("只能丢弃已跟踪文件的未暂存区块。".into());
        }
        let (src, files) = if op == HunkOp::Unstage {
            (Source::Index, &status.staged)
        } else {
            (Source::Work, &status.work)
        };
        if !files.contains(&hunk.file) {
            return Err("文件状态已变化，请刷新并重新选择区块。".into());
        }
        let now = self.patch(&src, &hunk.file)?;
        if now.raw.as_deref() != Some(&hunk.raw) {
            return Err("差异已变化，请刷新并重新选择区块。".into());
        }
        let hunk = now.hunk(&hunk.file, hunk.number).ok_or("未找到区块。")?;
        if hunk.file.code == '?' {
            // --no-index displays the entire new file as one hunk. Stage with Git's
            // usual filters and line-ending conversion, never reverse it on disk.
            return self.stage(status, Some(&hunk.file), true);
        }
        let part = hunk.isolated_patch(op);
        let mut args = vec!["apply", "--whitespace=nowarn"];
        if op != HunkOp::Discard {
            args.push("--cached");
        }
        if op != HunkOp::Stage {
            args.push("--reverse");
        }
        args.push("-");
        self.write(&args, Some(part))?;
        Ok(())
    }
}
