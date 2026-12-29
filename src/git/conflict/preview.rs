use super::*;
use std::{io::Write, ops::Range};

const INVALID: &str = "冲突标记不完整或嵌套，请用外部工具检查文件。";
const UNRESOLVED: &str = "文件仍有未解决的冲突，请先处理所有冲突块。";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Resolution {
    #[default]
    Pending,
    Current,
    Incoming,
    Both,
}

#[derive(Clone)]
pub struct Block {
    pub range: Range<usize>,
    pub current_label: String,
    pub incoming_label: String,
    pub current: String,
    pub incoming: String,
    pub base: Option<String>,
    pub resolution: Resolution,
}

#[derive(Clone)]
pub struct ConflictPreview {
    plan: ConflictPlan,
    pub text: String,
    pub blocks: Vec<Block>,
}

fn marker(line: &str, size: usize) -> Option<u8> {
    let first = *line.as_bytes().first()?;
    if !matches!(first, b'<' | b'|' | b'=' | b'>')
        || !line.as_bytes().get(..size)?.iter().all(|&c| c == first)
    {
        return None;
    }
    let tail = &line[size..];
    (tail.is_empty() || (first != b'=' && tail.starts_with([' ', '\t']))).then_some(first)
}

fn parse(text: &str, size: usize) -> Result<Vec<Block>> {
    let mut blocks = Vec::new();
    let mut offset = usize::from(text.starts_with('\u{feff}')) * 3;
    let mut start = None;
    let mut base = None;
    let mut middle = None;
    for raw in text[offset..].split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        let end = offset + raw.len();
        match marker(line, size) {
            Some(b'<') if start.is_none() => start = Some((offset, end, line[size..].trim())),
            Some(b'|') if start.is_some() && base.is_none() && middle.is_none() => {
                base = Some((offset, end));
            }
            Some(b'=') if start.is_some() && middle.is_none() => middle = Some((offset, end)),
            Some(b'>') => {
                let (from, left, label) = start.take().ok_or(INVALID)?;
                let (split, right) = middle.take().ok_or(INVALID)?;
                blocks.push(Block {
                    range: from..end,
                    current_label: label.into(),
                    incoming_label: line[size..].trim().into(),
                    current: text[left..base.map_or(split, |(pos, _)| pos)].into(),
                    incoming: text[right..offset].into(),
                    base: base.take().map(|(_, pos)| text[pos..split].into()),
                    resolution: Resolution::Pending,
                });
            }
            Some(_) => return Err(INVALID.into()),
            None => {}
        }
        offset = end;
    }
    if start.is_some() {
        return Err(INVALID.into());
    }
    Ok(blocks)
}

impl ConflictPreview {
    pub fn path(&self) -> &str {
        self.plan.path()
    }

    pub fn merged(&self, stage: bool) -> Result<String> {
        let mut text = String::with_capacity(self.text.len());
        let mut pos = 0;
        for block in &self.blocks {
            text.push_str(&self.text[pos..block.range.start]);
            pos = block.range.end;
            let original = &self.text[block.range.clone()];
            match block.resolution {
                Resolution::Pending if stage => return Err(UNRESOLVED.into()),
                Resolution::Pending => text.push_str(original),
                Resolution::Current => text.push_str(&block.current),
                Resolution::Incoming => text.push_str(&block.incoming),
                Resolution::Both => {
                    text.push_str(&block.current);
                    text.push_str(&block.incoming);
                }
            }
        }
        text.push_str(&self.text[pos..]);
        Ok(text)
    }
}

impl Git {
    fn marker_size(&self, path: &str) -> Result<usize> {
        let attr = self.text(&["check-attr", "-z", "conflict-marker-size", "--", path])?;
        Ok(attr
            .split_terminator('\0')
            .last()
            .and_then(|s| s.parse().ok())
            .filter(|&n| n > 0)
            .unwrap_or(7))
    }

    pub(super) fn check_markers(&self, path: &str) -> Result<()> {
        let file = self.root.join(path);
        if file.metadata().map_err(|e| e.to_string())?.len() > crate::git::blob::PREVIEW_BYTES {
            return Ok(());
        }
        let bytes = fs::read(file).map_err(|e| e.to_string())?;
        if let Ok(text) = std::str::from_utf8(&bytes)
            && !text.contains('\0')
            && !parse(text, self.marker_size(path)?)?.is_empty()
        {
            return Err(UNRESOLVED.into());
        }
        Ok(())
    }

    pub fn conflict_preview(&self, status: &Status, path: &str) -> Result<ConflictPreview> {
        let plan = self.conflict_snapshot(status, path, ConflictOp::Resolve)?;
        if plan.work.is_none() {
            return Err("工作区文件已删除，可选择一方或暂存删除结果。".into());
        }
        let file = self.root.join(path);
        if file.metadata().map_err(|e| e.to_string())?.len() > crate::git::blob::PREVIEW_BYTES {
            return Err("工作区文件超过 8 MiB，请使用外部工具处理。".into());
        }
        let bytes = fs::read(file).map_err(|e| e.to_string())?;
        if bytes.contains(&0) {
            return Err("二进制文件，请选择保留一方或使用外部工具。".into());
        }
        let text = String::from_utf8(bytes).map_err(|_| "文件不是 UTF-8 文本，请使用外部工具。")?;
        if text.lines().take(20_001).count() > 20_000 || text.lines().any(|l| l.len() > 16384) {
            return Err("文件行过长或超过 20,000 行，请使用外部工具处理。".into());
        }
        let size = self.marker_size(path)?;
        let blocks = match plan.stages.both_sides() {
            true => parse(&text, size)?,
            false => Vec::new(),
        };
        Ok(ConflictPreview { plan, text, blocks })
    }

    pub fn save_conflict(&self, preview: &mut ConflictPreview, stage: bool) -> Result<()> {
        let path = &preview.plan.path;
        let text = preview.merged(stage)?;
        let target = self.root.join(path);
        let status = self.status()?;
        let plan = self.conflict_snapshot(&status, path, ConflictOp::Resolve)?;
        if plan != preview.plan {
            return Err(CHANGED.into());
        }
        let oid = self.run(
            &["hash-object", "--stdin"],
            Some(text.as_bytes()),
            128,
            false,
        )?;
        let work = preview.plan.work.as_mut().unwrap();
        let oid = String::from_utf8_lossy(&oid);
        if oid.trim() != work.0 {
            let mut file = tempfile::NamedTempFile::new_in(target.parent().unwrap())
                .map_err(|e| e.to_string())?;
            file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
            file.as_file()
                .set_permissions(plan.work.unwrap().1)
                .map_err(|e| e.to_string())?;
            file.persist(&target).map_err(|e| e.to_string())?;
            work.0 = oid.trim().to_owned();
        }
        if stage {
            self.write(&["add", "-A", "--", path], None)
                .map_err(|e| format!("文件已保存，但暂存失败。请刷新后重试。\n{e}"))?;
        }
        Ok(())
    }
}
