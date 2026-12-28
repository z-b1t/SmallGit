use super::{File, Git, PREVIEW_BYTES, Result, Source, object, valid_oid};
use crate::git::Status;
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
    sync::{LazyLock, Mutex},
};

// Keep only sizes or object IDs, for one repository and a bounded number of short paths.
// No patch data, process, index handle or worktree content survives a request.
const MAX_ENTRIES: usize = 128;
const MAX_SPEC: usize = 1024;
#[derive(Default)]
struct Sizes {
    root: PathBuf,
    program: String,
    values: HashMap<Key, Entry>,
}
static SIZES: LazyLock<Mutex<Sizes>> = LazyLock::new(Mutex::default);

#[derive(Eq, PartialEq, Hash)]
enum Key {
    Index([u8; 20], String),
    Commit(String),
}

// Git writes the index checksum at EOF. Use it as an opaque change token,
// including for same-size rewrites with identical filesystem timestamps.
// A zero trailer (index.skipHash), missing file or unfamiliar layout is a miss.
fn index_token(dir: &Path) -> Option<[u8; 20]> {
    let mut index = fs::File::open(dir.join("index")).ok()?;
    let mut token = [0; 20];
    if index.seek(SeekFrom::End(-20)).ok()? < 12 {
        return None;
    }
    index.read_exact(&mut token).ok()?;
    (token != [0; 20]).then_some(token)
}

// With replacement refs an otherwise immutable ID can refer to different
// contents. Defer to Git for custom backends and unbounded packed ref lists.
pub(in crate::git) fn plain_refs(dir: &Path) -> bool {
    if std::env::var_os("GIT_REPLACE_REF_BASE").is_some()
        || dir.join("refs/replace").try_exists().unwrap_or(true)
        || dir.join("reftable").try_exists().unwrap_or(true)
    {
        return false;
    }
    let file = match fs::File::open(dir.join("packed-refs")) {
        Ok(f) => f,
        Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
    };
    const LIMIT: u64 = 256 * 1024;
    let mut reader = BufReader::new(file.take(LIMIT + 1));
    let mut line = Vec::new();
    loop {
        line.clear();
        match (&mut reader).take(4096).read_until(b'\n', &mut line) {
            Ok(0) => return reader.get_ref().limit() != 0,
            Err(_) | Ok(4096) => return false,
            Ok(_) => {
                if line
                    .split(|&b| b == b' ')
                    .nth(1)
                    .is_some_and(|name| name.starts_with(b"refs/replace/"))
                {
                    return false;
                }
            }
        }
    }
}

fn read_ref(path: &Path) -> Option<String> {
    let mut value = String::new();
    fs::File::open(path)
        .ok()?
        .take(1024)
        .read_to_string(&mut value)
        .ok()?;
    if value.len() == 1024 {
        return None;
    }
    value.truncate(value.trim_end().len());
    Some(value)
}

// Only fast-path detached HEAD and ordinary loose local refs. Git resolves
// packed refs, linked worktrees and other layouts on the uncached path.
fn head_id(dir: &Path) -> Option<String> {
    let mut oid = read_ref(&dir.join("HEAD"))?;
    if let Some(reference) = oid.strip_prefix("ref: ") {
        if !reference.starts_with("refs/heads/")
            || !Path::new(reference)
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
        {
            return None;
        }
        oid = read_ref(&dir.join(reference))?;
    }
    valid_oid(&oid).then_some(oid)
}

#[derive(Clone, Copy)]
enum Entry {
    Id([u8; 20]),
    Size(u64),
}

// Reuse IDs that Git already emitted. Never retain a second file list or
// read all the referenced objects as part of repository loading.
#[derive(Default)]
pub(in crate::git) struct Hints {
    index: Option<[u8; 20]>,
    items: Vec<(Key, Entry)>,
}

impl Hints {
    pub(in crate::git) fn status(git: &Git) -> Self {
        Self {
            index: index_token(&git.root.join(".git")),
            ..Self::default()
        }
    }

    pub(in crate::git) fn full(&self) -> bool {
        self.items.len() >= MAX_ENTRIES
    }

    pub(in crate::git) fn index(&mut self, path: &str, hex: &str) {
        if !self.full()
            && path.len() + ":0:".len() <= MAX_SPEC
            && let Some(token) = self.index
            && let Some(id) = object::id(hex)
        {
            self.items
                .push((Key::Index(token, path.into()), Entry::Id(id)));
        }
    }

    pub(in crate::git) fn commit(&mut self, commit: &str, path: &str, hex: &str) {
        if !self.full()
            && commit.len() == 40
            && path.len() + commit.len() < MAX_SPEC
            && let Some(id) = object::id(hex)
        {
            self.items
                .push((Key::Commit(format!("{commit}:{path}")), Entry::Id(id)));
        }
    }

    pub(in crate::git) fn install(self, git: &Git) {
        if !self.items.is_empty()
            && git.settings.git_path.is_empty()
            && plain_refs(&git.root.join(".git"))
            && (self.index.is_none() || self.index == index_token(&git.root.join(".git")))
        {
            git.remember(self.items.into_iter());
        }
    }
}

impl Git {
    fn preview_keys(&self, specs: &[String]) -> Option<Vec<Key>> {
        let dir = self.root.join(".git");
        if !self.root.is_absolute() || !dir.is_dir() || !plain_refs(&dir) {
            return None;
        }
        let mut index = None;
        let mut head = None;
        specs
            .iter()
            .map(|s| {
                if s.len() > MAX_SPEC || s.contains('\0') {
                    return None;
                }
                if let Some(path) = s.strip_prefix(":0:") {
                    let token = index.get_or_insert_with(|| index_token(&dir));
                    Some(Key::Index((*token)?, path.into()))
                } else if let Some(path) = s.strip_prefix("HEAD:") {
                    let oid = head.get_or_insert_with(|| head_id(&dir)).as_ref()?;
                    Some(Key::Commit(format!("{oid}:{path}")))
                } else {
                    let (oid, _) = s.split_once(':')?;
                    valid_oid(oid).then(|| Key::Commit(s.clone()))
                }
            })
            .collect()
    }

    fn remember(&self, entries: impl Iterator<Item = (Key, Entry)>) {
        let mut cache = SIZES.lock().unwrap();
        if cache.root != self.root || cache.program != self.settings.git_path {
            cache.values.clear();
            cache.root.clone_from(&self.root);
            cache.program.clone_from(&self.settings.git_path);
        }
        for (key, entry) in entries {
            if let Some(current) = cache.values.get_mut(&key) {
                if matches!(entry, Entry::Size(_)) {
                    *current = entry;
                }
            } else {
                if cache.values.len() == MAX_ENTRIES {
                    cache.values.clear();
                }
                cache.values.insert(key, entry);
            }
        }
    }

    // A preview may arrive without a preceding status (or outside the
    // bounded hint set). Only scan the index on single-file requests.
    fn local_size(&self, key: &Key, entry: Option<Entry>) -> Option<u64> {
        let dir = self.root.join(".git");
        let id = match entry {
            Some(Entry::Size(size)) => return Some(size),
            Some(Entry::Id(id)) => id,
            None if self.settings.git_path.is_empty() => {
                let Key::Index(_, path) = key else {
                    return None;
                };
                object::index_id(&dir, path)?
            }
            None => return None,
        };
        object::size(&dir, id)
    }

    fn check_sizes(&self, specs: &[String], warm: bool) -> Result<bool> {
        if specs.is_empty() {
            return Ok(false);
        }
        let Some(keys) = self.preview_keys(specs) else {
            return Ok(!warm
                && self
                    .blobs(specs, false)?
                    .iter()
                    .any(|b| b.size > PREVIEW_BYTES));
        };
        // Do not hold the lock while reading files or waiting for Git.
        let cached: Vec<_> = {
            let cache = SIZES.lock().unwrap();
            let same = cache.root == self.root && cache.program == self.settings.git_path;
            keys.iter()
                .map(|k| {
                    if same {
                        cache.values.get(k).copied()
                    } else {
                        None
                    }
                })
                .collect()
        };
        if cached.iter().all(|v| matches!(v, Some(Entry::Size(_)))) {
            return Ok(cached
                .iter()
                .any(|v| matches!(v, Some(Entry::Size(n)) if *n > PREVIEW_BYTES)));
        }
        let local: Option<Vec<_>> = if warm {
            // Loose objects have a cheap header. For packed deltas and other
            // layouts retain the bounded, no-fetch batch alongside history.
            if cached.iter().all(Option::is_some)
                && fs::read_dir(self.root.join(".git/objects/pack"))
                    .is_ok_and(|mut d| d.next().is_none())
            {
                return Ok(false);
            }
            None
        } else {
            keys.iter()
                .zip(cached)
                .map(|(key, entry)| self.local_size(key, entry))
                .collect()
        };
        let sizes = match local {
            Some(sizes) => sizes,
            None => self
                .blobs(specs, warm)?
                .into_iter()
                .map(|b| b.size)
                .collect(),
        };
        if self.preview_keys(specs).as_ref() != Some(&keys) {
            return Err("预览时文件版本已变化，请刷新后重试。".into());
        }
        let large = sizes.iter().any(|&size| size > PREVIEW_BYTES);
        self.remember(keys.into_iter().zip(sizes.into_iter().map(Entry::Size)));
        Ok(large)
    }

    pub(in crate::git) fn preview_too_large(&self, src: &Source, file: &File) -> Result<bool> {
        let specs: Vec<_> = src.objects(file).into_iter().flatten().collect();
        self.check_sizes(&specs, false)
    }

    pub(in crate::git) fn warm_previews(&self, status: &Status) {
        let specs: Vec<_> = [
            (Source::Work, &status.work),
            (Source::Index, &status.staged),
        ]
        .into_iter()
        .flat_map(|(source, files)| {
            files
                .iter()
                .take(32)
                .filter(|f| !f.submodule && !matches!(f.code, '?' | 'U'))
                .flat_map(move |file| source.objects(file).into_iter().flatten())
        })
        .collect();
        let _ = self.check_sizes(&specs, true);
    }
}
