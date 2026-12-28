use super::Result;
use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexLock {
    path: PathBuf,
    modified: SystemTime,
    size: u64,
}

impl IndexLock {
    pub(super) fn inspect(path: PathBuf) -> Option<Self> {
        let meta = path.symlink_metadata().ok()?;
        if !meta.is_file() {
            return None;
        }
        Some(Self {
            path,
            modified: meta.modified().ok()?,
            size: meta.len(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn backup_name(&self) -> String {
        let stamp = self
            .modified
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        format!("index.stale-{stamp}")
    }

    pub(super) fn recover(&self) -> Result<()> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_SHARE_DELETE permits the rename while excluding readers and writers.
            options.share_mode(4);
        }
        let file = options
            .open(&self.path)
            .map_err(|e| format!("索引锁被占用或无法打开。{e}"))?;
        file.try_lock()
            .map_err(|e| format!("无法独占索引锁。{e}"))?;
        if git_running().map_err(|e| format!("无法确认 Git 进程状态。{e}"))? {
            return Err("检测到仍在运行的 Git 进程，请等它结束后再试。".into());
        }
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if meta.modified().map_err(|e| e.to_string())? != self.modified || meta.len() != self.size {
            return Err("索引锁已变化，请重新检查。".into());
        }
        let backup = self.path.with_file_name(self.backup_name());
        if backup.exists() {
            return Err("同名索引锁备份已存在，请先检查原备份。".into());
        }
        fs::rename(&self.path, backup).map_err(|e| format!("备份索引锁失败。{e}"))
    }
}

#[cfg(windows)]
fn git_running() -> std::io::Result<bool> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_NO_MORE_FILES, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::*,
    };
    // SAFETY: the snapshot is owned until enumeration ends and the entry has the required size.
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if raw == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        let snapshot = OwnedHandle::from_raw_handle(raw);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = Process32FirstW(snapshot.as_raw_handle(), &mut entry);
        while found != 0 {
            let name = entry.szExeFile.split(|c| *c == 0).next().unwrap();
            if String::from_utf16_lossy(name).eq_ignore_ascii_case("git.exe") {
                return Ok(true);
            }
            found = Process32NextW(snapshot.as_raw_handle(), &mut entry);
        }
        let error = std::io::Error::last_os_error();
        match error.raw_os_error() {
            Some(code) if code == ERROR_NO_MORE_FILES as i32 => Ok(false),
            _ => Err(error),
        }
    }
}

#[cfg(not(windows))]
fn git_running() -> std::io::Result<bool> {
    let output = std::process::Command::new("ps")
        .args(["-A", "-o", "comm="])
        .output()?;
    if !output.status.success() {
        return Err(std::io::Error::other(output.status.to_string()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).lines().any(|name| {
        Path::new(name.trim())
            .file_name()
            .is_some_and(|n| n == "git")
    }))
}
