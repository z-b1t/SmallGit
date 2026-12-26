use super::{File, Git, Result, Source};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

pub const PREVIEW_BYTES: u64 = 8 * 1024 * 1024;
pub const EXTERNAL_BYTES: u64 = 48 * 1024 * 1024;

impl Source {
    // A missing side is either empty or the live working file (read separately).
    pub fn objects(&self, file: &File) -> [Option<String>; 2] {
        let old = file.old.as_ref().unwrap_or(&file.path);
        let path = &file.path;
        let before = if matches!(file.code, 'A' | '?') {
            None
        } else {
            match self {
                Self::Work => Some(format!(":0:{old}")),
                Self::Index => Some(format!("HEAD:{old}")),
                Self::History { parent, .. } => parent.as_ref().map(|base| format!("{base}:{old}")),
            }
        };
        let after = if file.code == 'D' {
            None
        } else {
            match self {
                Self::Work => None,
                Self::Index => Some(format!(":0:{path}")),
                Self::History { oid, .. } => Some(format!("{oid}:{path}")),
            }
        };
        [before, after]
    }
}

pub struct Blob {
    oid: String,
    pub size: u64,
}

impl Git {
    // Query metadata in a single process. NUL-separated input preserves paths
    // containing spaces or newlines. The output has only ASCII IDs and sizes.
    pub fn blobs<const N: usize>(&self, specs: [Option<String>; N]) -> Result<[Option<Blob>; N]> {
        let mut input = Vec::new();
        let mut result = std::array::from_fn(|_| None);
        for name in specs.iter().flatten() {
            input.extend_from_slice(name.as_bytes());
            input.push(0);
        }
        if input.is_empty() {
            return Ok(result);
        }
        let bytes = self.run(
            &["cat-file", "--batch-check", "-z"],
            Some(&input),
            64 * 1024,
            false,
        )?;
        let bad = "无法确认 Git 文件版本，请刷新后重试。";
        let mut lines = std::str::from_utf8(&bytes).map_err(|_| bad)?.lines();
        for (spec, slot) in specs.iter().zip(&mut result) {
            if spec.is_none() {
                continue;
            }
            let mut fields = lines.next().ok_or(bad)?.split(' ');
            let oid = fields.next().ok_or(bad)?;
            if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(bad.into());
            }
            if fields.next() != Some("blob") {
                return Err("子模块或目录不支持文件比较。".into());
            }
            let size = fields.next().ok_or(bad)?.parse().map_err(|_| bad)?;
            *slot = Some(Blob {
                oid: oid.into(),
                size,
            });
        }
        Ok(result)
    }

    pub fn export_blob(&self, blob: Blob, path: &Path) -> Result<()> {
        if blob.size > EXTERNAL_BYTES {
            return Err("文件超过 48 MiB，已跳过外部比较。".into());
        }
        let mut out = fs::File::create_new(path).map_err(|e| e.to_string())?;
        self.stream(&["cat-file", "blob", &blob.oid], move |pipe| {
            let mut input = pipe.take(blob.size + 1);
            let n = std::io::copy(&mut input, &mut out).map_err(|e| e.to_string())?;
            if n != blob.size {
                return Err("Git 文件大小不符，请刷新重试。".into());
            }
            out.flush().map_err(|e| e.to_string())
        })
    }
}
