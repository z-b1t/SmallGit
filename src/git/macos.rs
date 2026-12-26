use super::{Git, Result};
use crate::settings::Settings;
use std::{
    env,
    ffi::OsStr,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

static AUTO_GIT: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn is_executable(path: &Path) -> bool {
    path.is_absolute()
        && path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn search_dirs(path: &OsStr) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for dir in env::split_paths(path).chain(
        [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ]
        .map(PathBuf::from),
    ) {
        if dir.is_absolute() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

fn candidates(path: &OsStr) -> impl Iterator<Item = PathBuf> {
    // /usr/bin/git may be an installer shim on a fresh Mac. Try it last.
    let system = Path::new("/usr/bin/git");
    search_dirs(path)
        .into_iter()
        .map(|dir| dir.join("git"))
        .filter(move |p| p != system)
        .chain([system.to_owned()])
}

impl Git {
    pub fn reset_auto_git() {
        *AUTO_GIT.lock().unwrap() = None;
    }

    pub fn git_program(&self) -> Result<PathBuf> {
        if !self.settings.git_path.is_empty() {
            let file = PathBuf::from(&self.settings.git_path);
            return is_executable(&file)
                .then_some(file)
                .ok_or_else(|| "指定的 Git 不存在或不可执行，请检查设置中的路径和权限。".into());
        }
        let cached = AUTO_GIT.lock().unwrap().clone();
        if let Some(file) = cached.filter(|p| is_executable(p)) {
            return Ok(file);
        }
        for file in
            candidates(&env::var_os("PATH").unwrap_or_default()).filter(|p| is_executable(p))
        {
            let Some(path) = file.to_str() else { continue };
            // Probe through the same time-limited runner with an explicit path,
            // so this call never enters automatic resolution again.
            let probe = Git::configured(
                env::temp_dir(),
                Arc::new(Settings {
                    git_path: path.to_owned(),
                    ..Settings::default()
                }),
            );
            if probe.version().is_ok() {
                *AUTO_GIT.lock().unwrap() = Some(file.clone());
                return Ok(file);
            }
        }
        Err("未找到可用的 Git。请在终端执行 xcode-select --install，或在设置中指定 Git 可执行文件。".into())
    }

    pub(super) fn command(&self) -> Result<Command> {
        let file = self.git_program()?;
        let mut cmd = Command::new(&file);
        let dirs = search_dirs(&env::var_os("PATH").unwrap_or_default());
        // Finder's PATH may omit tools used by SSH, commit signing and hooks.
        let path = env::join_paths(
            file.parent()
                .into_iter()
                .chain(dirs.iter().map(PathBuf::as_path)),
        )
        .map_err(|e| format!("无法构建 Git 的搜索路径。{e}"))?;
        cmd.env("PATH", path).process_group(0);
        Ok(cmd)
    }
}

pub(super) fn stop(child: &Child) {
    // SAFETY: process_group(0) assigned this unreaped child its own group.
    // Keep the leader unreaped until both signals have been sent to avoid PID reuse.
    let Ok(group) = i32::try_from(child.id()) else {
        return;
    };
    if group > 1 && unsafe { libc::killpg(group, libc::SIGTERM) } == 0 {
        thread::sleep(Duration::from_millis(150));
        unsafe {
            libc::killpg(group, libc::SIGKILL);
        }
    }
}

pub(super) fn finish_pipes<T>(
    out: &thread::JoinHandle<T>,
    err: &thread::JoinHandle<T>,
) -> Result<()> {
    // A detached helper can keep inherited descriptors open after Git exits.
    let start = Instant::now();
    while !out.is_finished() || !err.is_finished() {
        if start.elapsed() >= Duration::from_secs(3) {
            return Err("Git 已退出，但辅助程序仍占用输出管道。请刷新并核对仓库状态。".into());
        }
        thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finder_search_skips_relative_paths_and_defers_system_git() {
        let list: Vec<_> = candidates(OsStr::new("/usr/bin:.:/opt/tools::/opt/tools")).collect();
        assert!(list.iter().all(|p| p.is_absolute()));
        assert_eq!(list[0], Path::new("/opt/tools/git"));
        assert_eq!(list.last().unwrap(), Path::new("/usr/bin/git"));
        assert_eq!(list.iter().filter(|p| p.ends_with("tools/git")).count(), 1);
        assert!(list.contains(&PathBuf::from("/opt/homebrew/bin/git")));
    }

    #[test]
    fn cancellation_reaches_the_helper_and_does_not_kill_other_groups() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("fake git");
        std::fs::write(
            &script,
            r#"#!/bin/sh
/bin/sh -c 'trap "touch stopped; exit 0" TERM; touch ready; while :; do sleep 1; done' &
wait
"#,
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let git = Git::configured(
            dir.path().into(),
            Arc::new(Settings {
                git_path: script.display().to_string(),
                ..Settings::default()
            }),
        );
        let task = git.clone();
        let worker = thread::spawn(move || task.read(&["fetch"]));
        let start = Instant::now();
        while !dir.path().join("ready").exists() {
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(10));
        }
        git.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(worker.join().unwrap().unwrap_err().contains("中止"));
        assert!(dir.path().join("stopped").is_file());
        assert!(Git::new(dir.path().into()).version().is_ok());
    }
}
