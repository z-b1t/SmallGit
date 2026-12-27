mod object;
pub(super) mod preview;

use super::{File, Git, Result, Source};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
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

const INVALID: &str = "无法确认 Git 文件版本，请刷新后重试。";
const TOO_LARGE: &str = "文件超过 48 MiB，已跳过外部比较。";

#[derive(PartialEq, Eq)]
struct Blob {
    oid: String,
    size: u64,
}

impl Blob {
    fn parse(header: &str) -> Result<Self> {
        let mut fields = header.split(' ');
        let oid = fields.next().ok_or(INVALID)?;
        if !valid_oid(oid) {
            return Err(INVALID.into());
        }
        if fields.next() != Some("blob") {
            return Err("子模块或目录不支持文件比较。".into());
        }
        let size = fields.next().ok_or(INVALID)?.parse().map_err(|_| INVALID)?;
        if fields.next().is_some() {
            return Err(INVALID.into());
        }
        Ok(Self {
            oid: oid.into(),
            size,
        })
    }
}
fn valid_oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Git {
    pub(super) fn check_blobs(&self, ids: &[String]) -> Result<()> {
        self.blobs(ids, false).map(|_| ())
    }

    // Query metadata in a single process. NUL-separated input preserves paths
    // containing spaces or newlines. The output has only ASCII IDs and sizes.
    fn blobs(&self, specs: &[String], warm: bool) -> Result<Vec<Blob>> {
        let mut input = Vec::new();
        for name in specs {
            input.extend_from_slice(name.as_bytes());
            input.push(0);
        }
        // Do not fetch objects just because a partial clone was opened.
        let args = if warm {
            &["--no-lazy-fetch", "cat-file", "--batch-check", "-z"][..]
        } else {
            &["cat-file", "--batch-check", "-z"][..]
        };
        let bytes = self.run(args, Some(&input), 64 * 1024, false)?;
        let lines = std::str::from_utf8(&bytes).map_err(|_| INVALID)?.lines();
        let blobs = lines.map(Blob::parse).collect::<Result<Vec<_>>>()?;
        if blobs.len() != specs.len() {
            return Err(INVALID.into());
        }
        Ok(blobs)
    }

    // Each destination is in its own fresh subdirectory of the comparison
    // tempdir. Check every side before creating the first file. Only request
    // contents by the immutable IDs returned during this exchange.
    pub fn export_snapshots(
        &self,
        files: Vec<(Option<String>, PathBuf)>,
        work: Option<(fs::File, PathBuf)>,
    ) -> Result<()> {
        let work_size = match &work {
            Some((f, _)) => f.metadata().map_err(|e| e.to_string())?.len(),
            None => 0,
        };
        if work_size > EXTERNAL_BYTES {
            return Err(TOO_LARGE.into());
        }
        if files.iter().all(|(spec, _)| spec.is_none()) {
            for (_, path) in files {
                create_snapshot(&path)?;
            }
            return copy_work(work);
        }
        self.interact(
            &["cat-file", "--batch-command", "-z"],
            move |mut stdin, stdout| {
                let mut reader = BufReader::new(stdout);
                let mut versions = Vec::with_capacity(files.len());
                for (spec, path) in files {
                    let blob = if let Some(spec) = spec {
                        let blob = request(&mut stdin, &mut reader, "info", &spec)?;
                        if blob.size > EXTERNAL_BYTES {
                            return Err(TOO_LARGE.into());
                        }
                        Some(blob)
                    } else {
                        None
                    };
                    versions.push((blob, path));
                }
                let export = move || {
                    for (blob, path) in versions {
                        let mut out = create_snapshot(&path)?;
                        if let Some(blob) = blob {
                            if request(&mut stdin, &mut reader, "contents", &blob.oid)? != blob {
                                return Err(INVALID.into());
                            }
                            copy_body(&mut reader, &mut out, blob.size)?;
                        }
                    }
                    Ok(())
                };
                // Start both copies only after every size has been checked.
                // Small files don't justify starting a second I/O worker.
                if work_size >= 1024 * 1024 {
                    std::thread::scope(|scope| {
                        let local = scope.spawn(move || copy_work(work));
                        let result = export();
                        local.join().map_err(|_| "复制工作区文件失败")??;
                        result
                    })
                } else {
                    export()?;
                    copy_work(work)
                }
            },
        )
    }
}

fn copy_work(work: Option<(fs::File, PathBuf)>) -> Result<()> {
    if let Some((file, path)) = work {
        let mut out = create_snapshot(&path)?;
        // Enforce the limit again in case the open file grew during preflight.
        let n = std::io::copy(&mut file.take(EXTERNAL_BYTES + 1), &mut out)
            .map_err(|e| e.to_string())?;
        if n > EXTERNAL_BYTES {
            return Err(TOO_LARGE.into());
        }
    }
    Ok(())
}

fn create_snapshot(path: &std::path::Path) -> Result<fs::File> {
    fs::create_dir(path.parent().ok_or(INVALID)?).map_err(|e| e.to_string())?;
    fs::File::create_new(path).map_err(|e| e.to_string())
}

fn request(
    input: &mut impl Write,
    output: &mut impl BufRead,
    command: &str,
    spec: &str,
) -> Result<Blob> {
    if spec.contains('\0') {
        return Err(INVALID.into());
    }
    input
        .write_all(format!("{command} {spec}\0").as_bytes())
        .map_err(|e| e.to_string())?;
    // -z affects input only. Successful headers contain no paths. Reject
    // incomplete, malformed or oversized lines instead of trusting a length.
    let mut header = String::new();
    output
        .take(256)
        .read_line(&mut header)
        .map_err(|e| e.to_string())?;
    Blob::parse(header.strip_suffix('\n').ok_or(INVALID)?)
}

fn copy_body(reader: &mut impl Read, out: &mut impl Write, size: u64) -> Result<()> {
    let n = std::io::copy(&mut reader.take(size), out).map_err(|e| e.to_string())?;
    let mut delimiter = [0];
    if n != size || reader.read_exact(&mut delimiter).is_err() || delimiter != [b'\n'] {
        return Err("Git 文件大小不符，请刷新重试。".into());
    }
    out.flush().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncated_or_misframed_snapshots_are_rejected() {
        for body in [b"a".as_slice(), b"abc", b"abcd\n"] {
            assert!(copy_body(&mut &body[..], &mut std::io::sink(), 3).is_err());
        }
        let mut data = b"a\0\n\nnext".as_slice();
        let mut bytes = Vec::new();
        copy_body(&mut data, &mut bytes, 3).unwrap();
        assert_eq!(bytes, b"a\0\n");
        assert_eq!(data, b"next");
    }
}
