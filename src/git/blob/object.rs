//! Read-only shortcuts for the metadata check, never for generating a diff.
//! Unsupported formats and incomplete reads always go through cat-file.
use miniz_oxide::inflate::{TINFLStatus, decompress_slice_iter_to_slice};
use std::{
    fs::{self, File},
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
};

type Id = [u8; 20];

fn number(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

fn regular(path: &Path) -> Option<File> {
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    File::open(path).ok()
}

// A direct preview can precede the first status query. Only scan a small,
// ordinary v2 index and only use exact stage-zero matches. The format is
// described in gitformat-index. Never read the whole index into memory.
pub(super) fn index_id(dir: &Path, path: &str) -> Option<Id> {
    let index = regular(&dir.join("index"))?;
    if index.metadata().ok()?.len() > 256 * 1024 {
        return None;
    }
    let mut file = BufReader::new(index);
    let mut header = [0; 12];
    file.read_exact(&mut header).ok()?;
    if &header[..8] != b"DIRC\0\0\0\x02" {
        return None;
    }
    let count = number(&header[8..])?;
    let mut entry = [0; 62];
    let mut name = [0; 1024];
    for _ in 0..count.min(4096) {
        file.read_exact(&mut entry).ok()?;
        let flags = u16::from_be_bytes([entry[60], entry[61]]);
        let len = (flags & 0xfff) as usize;
        if flags & 0x4000 != 0 || len == 0 || len >= name.len() {
            return None;
        }
        file.read_exact(&mut name[..=len]).ok()?;
        if name[len] != 0 {
            return None;
        }
        match name[..len].cmp(path.as_bytes()) {
            std::cmp::Ordering::Greater => return None,
            std::cmp::Ordering::Equal => {
                if flags & 0x3000 != 0 || !matches!(number(&entry[24..28])?, 0o100644 | 0o100755) {
                    return None;
                }
                return entry[40..60].try_into().ok();
            }
            std::cmp::Ordering::Less => {
                let used = 63 + len;
                file.seek_relative((used.next_multiple_of(8) - used) as i64)
                    .ok()?;
            }
        }
    }
    None
}

pub(super) fn id(hex: &str) -> Option<Id> {
    if hex.len() != 40 || !hex.is_ascii() {
        return None;
    }
    let mut bytes = [0; 20];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    (bytes != [0; 20]).then_some(bytes)
}

pub(super) fn size(dir: &Path, oid: Id) -> Option<u64> {
    use std::fmt::Write;
    let mut hex = String::with_capacity(40);
    for b in oid {
        write!(hex, "{b:02x}").ok()?;
    }
    let objects = dir.join("objects");
    let path = objects.join(&hex[..2]).join(&hex[2..]);
    if let Some(mut file) = regular(&path) {
        // Only inflate the "blob <size>\0" prefix, even for a multi-GB file.
        let mut input = [0; 512];
        let n = file.read(&mut input).ok()?;
        let mut data = [0; 32];
        let n = match decompress_slice_iter_to_slice(
            &mut data,
            std::iter::once(&input[..n]),
            true,
            false,
        ) {
            Ok(n) => n,
            Err(TINFLStatus::HasMoreOutput) => data.len(),
            Err(_) => return None,
        };
        let end = data[..n].iter().position(|&b| b == 0)?;
        return std::str::from_utf8(&data[..end])
            .ok()?
            .strip_prefix("blob ")?
            .parse()
            .ok();
    }
    // Bound directory and random I/O even if a repository has many packs.
    for entry in fs::read_dir(objects.join("pack")).ok()?.take(24) {
        let path = entry.ok()?.path();
        if path.extension().is_some_and(|s| s == "idx")
            && let Some(size) = packed_size(&path, &oid)
        {
            return Some(size);
        }
    }
    None
}

fn at<const N: usize>(file: &mut File, offset: u64) -> Option<[u8; N]> {
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut value = [0; N];
    file.read_exact(&mut value).ok()?;
    Some(value)
}

// gitformat-pack: look up the exact ID in a v2 pack index, then read
// just the pack entry header. A delta header describes the instructions,
// not the resolved blob, so it must never be used as the file size.
fn packed_size(path: &Path, oid: &Id) -> Option<u64> {
    let mut idx = regular(path)?;
    let table = at::<1032>(&mut idx, 0)?;
    if &table[..8] != b"\xfftOc\0\0\0\x02" {
        return None;
    }
    let slot = 8 + 4 * usize::from(oid[0]);
    let mut low = if slot == 8 {
        0
    } else {
        number(&table[slot - 4..slot])? as u64
    };
    let mut high = number(&table[slot..slot + 4])? as u64;
    let total = number(&table[1028..])? as u64;
    let end = idx.metadata().ok()?.len();
    if high > total || end < 1032 + 28 * total + 40 {
        return None;
    }
    while low < high {
        let mid = low + (high - low) / 2;
        match at::<20>(&mut idx, 1032 + mid * 20)?.cmp(oid) {
            std::cmp::Ordering::Less => low = mid + 1,
            std::cmp::Ordering::Greater => high = mid,
            std::cmp::Ordering::Equal => {
                let offset = u32::from_be_bytes(at(&mut idx, 1032 + 24 * total + 4 * mid)?);
                if offset & 0x8000_0000 != 0 || offset < 12 {
                    return None;
                }
                let mut pack = regular(&path.with_extension("pack"))?;
                let len = pack.metadata().ok()?.len();
                if len < u64::from(offset) + 30
                    || at::<20>(&mut pack, len - 20)? != at::<20>(&mut idx, end - 40)?
                {
                    return None;
                }
                let pack_header = at::<12>(&mut pack, 0)?;
                if &pack_header[..4] != b"PACK"
                    || !matches!(number(&pack_header[4..8])?, 2 | 3)
                    || number(&pack_header[8..])? as u64 != total
                {
                    return None;
                }
                return blob_size(&at::<10>(&mut pack, offset.into())?);
            }
        }
    }
    None
}

fn blob_size(header: &[u8]) -> Option<u64> {
    let first = *header.first()?;
    if first & 0x70 != 0x30 {
        return None;
    }
    let mut size = (first & 15) as u64;
    if first & 128 == 0 {
        return Some(size);
    }
    for (byte, shift) in header[1..].iter().zip((4..=56).step_by(7)) {
        size |= ((byte & 127) as u64) << shift;
        if byte & 128 == 0 {
            return Some(size);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_non_delta_blob_headers_have_a_size() {
        assert_eq!(blob_size(&[0x30]), Some(0));
        assert_eq!(blob_size(&[0xbf, 0x01]), Some(31));
        assert_eq!(
            blob_size(&[0xb1, 0x80, 0x80, 0x20]),
            Some(8 * 1024 * 1024 + 1)
        );
        for data in [
            &[][..],
            &[0x10],
            &[0x20],
            &[0x60],
            &[0x70],
            &[0xb0],
            &[0xbf; 10],
        ] {
            assert_eq!(blob_size(data), None);
        }
    }

    #[test]
    fn exact_index_and_blob_lookups_before_and_after_repacking() {
        let tmp = tempfile::tempdir().unwrap();
        let git = crate::git::Git::new(tmp.path().into());
        git.read(&["init", "-q", "--object-format=sha1"]).unwrap();
        git.read(&["config", "core.autocrlf", "false"]).unwrap();
        let dir = git.root.join(".git");
        let path = "z [1].txt";
        fs::write(git.root.join("abc"), b"skip").unwrap();
        fs::write(git.root.join(path), b"test").unwrap();
        git.read(&["add", "--", "abc", path]).unwrap();
        git.read(&["update-index", "--index-version", "2"]).unwrap();
        let oid = id(&git.text(&["rev-parse", &format!(":0:{path}")]).unwrap()).unwrap();
        assert_eq!(index_id(&dir, path), Some(oid));
        assert_eq!(index_id(&dir, "z"), None);
        assert_eq!(size(&dir, oid), Some(4));
        git.read(&["repack", "-ad"]).unwrap();
        git.read(&["prune-packed"]).unwrap();
        assert_eq!(size(&dir, oid), Some(4));
        git.read(&["update-index", "--index-version", "4"]).unwrap();
        assert_eq!(index_id(&dir, path), None);
    }
}
