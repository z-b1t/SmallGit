use std::{
    io::{Read, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(not(target_os = "macos"))]
use std::process::Command;

pub type Result<T> = std::result::Result<T, String>;
pub const PATCH_LIMIT: usize = 2 * 1024 * 1024;
const LIMIT: usize = 48 * 1024 * 1024;

#[derive(Clone, Default)]
pub struct Git {
    pub root: PathBuf,
    pub settings: Arc<crate::settings::Settings>,
    pub cancel: Arc<AtomicBool>,
    pub local_only: bool,
}

#[cfg(windows)]
mod process_group {
    use std::{
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
        process::Child,
        ptr,
    };

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn WaitForSingleObject(handle: RawHandle, timeout: u32) -> u32;
        fn CreateJobObjectW(attributes: *const std::ffi::c_void, name: *const u16) -> RawHandle;
        fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
        fn CancelSynchronousIo(handle: RawHandle) -> i32;
        fn TerminateJobObject(job: RawHandle, code: u32) -> i32;
    }

    // Git for Windows can launch a second Git process, hooks, and helpers
    // inheriting its pipes. Track just this invocation and its descendants.
    pub fn attach(child: &Child) -> Option<OwnedHandle> {
        // SAFETY: both null arguments are optional, so this creates a private job.
        let raw = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if raw.is_null() {
            return None;
        }
        // SAFETY: the non-null handle was newly created and ownership transfers once.
        let job = unsafe { OwnedHandle::from_raw_handle(raw) };
        // SAFETY: job and child own both handles throughout the call.
        (unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } != 0)
            .then_some(job)
    }
    pub fn stop(job: &OwnedHandle) -> bool {
        // SAFETY: only the live private job created for this child is supplied.
        unsafe { TerminateJobObject(job.as_raw_handle(), 1) != 0 }
    }
    pub fn interrupt<T>(worker: &std::thread::JoinHandle<T>) {
        // SAFETY: this is our pipe worker's live thread handle.
        unsafe {
            CancelSynchronousIo(worker.as_raw_handle());
        }
    }
    pub fn wait_for_exit(child: &Child) {
        // SAFETY: child owns the process handle throughout this bounded wait.
        // It is signalled immediately on exit, including for short commands.
        unsafe {
            WaitForSingleObject(child.as_raw_handle(), 40);
        }
    }
}

#[cfg(windows)]
use process_group::wait_for_exit;

#[cfg(not(windows))]
fn wait_for_exit(_: &std::process::Child) {
    thread::sleep(Duration::from_millis(4));
}

fn read_pipe(mut pipe: impl Read, limit: usize, drain: bool) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    (&mut pipe)
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)?;
    // Drain excess data without keeping the entire diff or progress log in memory.
    if drain && bytes.len() > limit {
        std::io::copy(&mut pipe, &mut std::io::sink())?;
    }
    Ok(bytes)
}

fn message(text: &[u8]) -> String {
    // Avoid reflecting URL credentials into the UI.
    let mut s = String::from_utf8_lossy(text).trim().to_string();
    let mut cursor = 0;
    while let Some(i) = s[cursor..].find("://") {
        let start = cursor + i + 3;
        let host = s[start..]
            .split(['/', ' ', '\n', '\r', '\t'])
            .next()
            .unwrap_or_default();
        if let Some(n) = host.rfind('@') {
            s.replace_range(start..start + n, "***");
        }
        cursor = start;
    }
    s.chars().take(1500).collect()
}

impl Git {
    pub fn new(root: PathBuf) -> Self {
        Self::configured(root, Arc::default())
    }
    pub fn configured(root: PathBuf, settings: Arc<crate::settings::Settings>) -> Self {
        Self {
            root,
            settings,
            cancel: Arc::default(),
            local_only: false,
        }
    }
    pub fn read(&self, args: &[&str]) -> Result<Vec<u8>> {
        self.run(args, None, LIMIT, false)
    }
    pub fn text(&self, args: &[&str]) -> Result<String> {
        let bytes = self.read(args)?;
        let mut text = String::from_utf8(bytes).map_err(|_| "Git 返回了不支持的路径编码")?;
        text.truncate(text.trim_end_matches(['\r', '\n']).len());
        Ok(text)
    }

    // Writers need an exit status and bounded diagnostics, never a complete
    // copy of their progress log. Keep draining both pipes, including hooks.
    pub(super) fn write(&self, args: &[&str], input: Option<Vec<u8>>) -> Result<()> {
        let (status, out, err) = self.invoke(args, input, |pipe| {
            read_pipe(pipe, 64 * 1024, true).map_err(|e| e.to_string())
        })?;
        check_exit(args, status, &out, &err, false)
    }

    pub fn run(
        &self,
        args: &[&str],
        input: Option<&[u8]>,
        limit: usize,
        allow_exit_one: bool,
    ) -> Result<Vec<u8>> {
        let preview = limit == PATCH_LIMIT && matches!(args.first(), Some(&"diff" | &"diff-tree"));
        let (status, out, err) = self.invoke(args, input.map(<[u8]>::to_vec), move |pipe| {
            read_pipe(pipe, limit, !preview).map_err(|e| e.to_string())
        })?;
        if preview && out.len() > limit {
            return Ok(out);
        }
        check_exit(args, status, &out, &err, allow_exit_one)?;
        if out.len() > limit {
            return Err("Git 输出过大，请缩小仓库或历史范围后重试".into());
        }
        Ok(out)
    }

    pub(super) fn stream<T: Send + 'static>(
        &self,
        args: &[&str],
        consume: impl FnOnce(ChildStdout) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (status, out, err) = self.invoke(args, None, consume)?;
        check_exit(args, status, &[], &err, false)?;
        Ok(out)
    }

    fn invoke<T: Send + 'static>(
        &self,
        args: &[&str],
        input: Option<Vec<u8>>,
        consume: impl FnOnce(ChildStdout) -> Result<T> + Send + 'static,
    ) -> Result<(ExitStatus, T, Vec<u8>)> {
        let child = self.start(args, input.is_some())?;
        let timeout = match args.first().copied() {
            Some("--version") => 5,
            Some("clone") => 900,
            Some("fetch" | "push") => 300,
            _ => 120,
        };
        self.collect(child, args, input, consume, Duration::from_secs(timeout))
    }

    // Keep a single cat-file process for both the metadata and the contents.
    // The same worker owns both pipes, so cancellation also covers a blocked write.
    pub(super) fn interact<T: Send + 'static>(
        &self,
        args: &[&str],
        consume: impl FnOnce(ChildStdin, ChildStdout) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let mut child = self.start(args, true)?;
        let input = child.stdin.take().unwrap();
        let (status, out, err) = self.collect(
            child,
            args,
            None,
            move |pipe| consume(input, pipe),
            Duration::from_secs(120),
        )?;
        check_exit(args, status, &[], &err, false)?;
        Ok(out)
    }

    fn start(&self, args: &[&str], piped: bool) -> Result<Child> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("已取消操作".into());
        }
        #[cfg(not(target_os = "macos"))]
        let mut cmd = Command::new(self.settings.git_program());
        #[cfg(target_os = "macos")]
        let mut cmd = self.command()?;
        if self.local_only {
            // Partial clones can otherwise fetch missing objects during a diff.
            cmd.env("GIT_NO_LAZY_FETCH", "1")
                .env("GIT_ALLOW_PROTOCOL", "");
        }
        if args.first() == Some(&"fetch") && args.contains(&"--no-write-fetch-head") {
            cmd.env("GCM_INTERACTIVE", "Never")
                .env("GIT_ASKPASS", "")
                .env("SSH_ASKPASS", "");
        }
        if args.first() == Some(&"clone") {
            cmd.env("GIT_ALLOW_PROTOCOL", "https:ssh:file");
        }
        // stash push -u uses an internal :/ pathspec to clean up the files it saved.
        // Selected stash paths are individually prefixed with :(literal).
        if args.first() != Some(&"stash") {
            cmd.arg("--literal-pathspecs");
        }
        cmd.current_dir(&self.root)
            .args([
                "--no-pager",
                "-c",
                "color.ui=false",
                "-c",
                "core.quotepath=false",
                "-c",
                "log.showSignature=false",
            ])
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_MERGE_AUTOEDIT", "no")
            .env("LC_ALL", "C")
            .stdin(if piped { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for key in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_OBJECT_DIRECTORY",
            "GIT_PREFIX",
        ] {
            cmd.env_remove(key);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd.spawn().map_err(|e| {
            #[cfg(target_os = "macos")]
            if self.settings.git_path.is_empty() {
                Self::reset_auto_git();
            }
            format!("无法启动 Git，请检查 Git 是否已安装及仓库路径是否有效。{e}")
        })
    }

    fn collect<T: Send + 'static>(
        &self,
        mut child: std::process::Child,
        args: &[&str],
        input: Option<Vec<u8>>,
        consume: impl FnOnce(ChildStdout) -> Result<T> + Send + 'static,
        timeout: Duration,
    ) -> Result<(ExitStatus, T, Vec<u8>)> {
        #[cfg(windows)]
        let group = process_group::attach(&child);
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        // A helper can outlive Git and keep any of the three pipes open.
        // Disconnection signals that all workers have finished their I/O.
        let (tx, done) = std::sync::mpsc::channel::<()>();
        let writer = input.map(|data| {
            let mut pipe = child.stdin.take().unwrap();
            let guard = tx.clone();
            thread::spawn(move || {
                let _guard = guard;
                pipe.write_all(&data)
            })
        });
        let guard = tx.clone();
        let stdout = thread::spawn(move || {
            let _guard = guard;
            consume(out)
        });
        let stderr = thread::spawn(move || {
            let _guard = tx;
            read_pipe(err, 64 * 1024, true)
        });
        let start = Instant::now();
        // Killing an index writer bypasses Git's lock cleanup and autostash recovery.
        let integrating = matches!(args.first(), Some(&"merge" | &"rebase"));
        let mut exit = None;
        #[cfg(target_os = "macos")]
        let mut exited_at = None;
        let status = loop {
            if exit.is_none() {
                exit = child.try_wait().map_err(|e| e.to_string())?;
            }
            let cancelled = self.cancel.load(Ordering::Relaxed);
            let grace = matches!(
                args.first(),
                Some(&"log" | &"diff" | &"diff-tree" | &"status")
            ) && start.elapsed() < Duration::from_millis(100);
            if !integrating && ((cancelled && !grace) || start.elapsed() >= timeout) {
                #[cfg(windows)]
                {
                    if !group.as_ref().is_some_and(process_group::stop) && exit.is_none() {
                        use std::os::windows::process::CommandExt;
                        let _ = Command::new("taskkill.exe")
                            .args(["/PID", &child.id().to_string(), "/T", "/F"])
                            .creation_flags(0x08000000)
                            .output();
                    }
                    process_group::interrupt(&stdout);
                    process_group::interrupt(&stderr);
                    if let Some(w) = &writer {
                        process_group::interrupt(w);
                    }
                }
                if exit.is_none() {
                    #[cfg(target_os = "macos")]
                    super::macos::stop(&child);
                    let _ = child.kill();
                    let _ = child.wait();
                }
                let _ = done.recv_timeout(Duration::from_millis(100));
                return Err(if cancelled {
                    "已请求中止。请刷新并检查仓库状态。"
                } else {
                    "Git 操作超时，请检查网络、凭据或仓库状态。"
                }
                .into());
            }
            if let Some(status) = exit {
                if matches!(
                    done.recv_timeout(Duration::from_millis(20)),
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
                ) {
                    break status;
                }
                // Bound the wait for all pipes if a detached Mac helper inherited them.
                #[cfg(target_os = "macos")]
                if exited_at.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(3) {
                    return Err(
                        "Git 已退出，但辅助程序仍占用输出管道。请刷新并核对仓库状态。".into(),
                    );
                }
            } else {
                wait_for_exit(&child);
            }
        };
        let out = stdout.join().map_err(|_| "读取 Git 输出失败")??;
        let err = stderr
            .join()
            .map_err(|_| "读取 Git 错误信息失败")?
            .map_err(|e| e.to_string())?;
        if let Some(w) = writer {
            let sent = w.join().map_err(|_| "写入 Git 输入失败")?;
            if status.success() {
                sent.map_err(|e| e.to_string())?;
            }
        }
        Ok((status, out, err))
    }
}

fn check_exit(
    args: &[&str],
    status: ExitStatus,
    out: &[u8],
    err: &[u8],
    allow_one: bool,
) -> Result<()> {
    if status.success() || allow_one && status.code() == Some(1) {
        return Ok(());
    }
    let detail = message(if err.is_empty() { out } else { err });
    Err(format!(
        "git {} 执行失败。{}",
        args[0],
        if detail.is_empty() {
            status.to_string()
        } else {
            detail
        }
    ))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn helper(mode: &str) -> Command {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args([
            "--exact",
            "git::process::tests::inherited_pipe",
            "--nocapture",
        ])
        .creation_flags(0x08000000)
        .env("SMALLGIT_TEST_PIPE", mode);
        cmd
    }

    #[test]
    fn inherited_pipe() {
        match std::env::var("SMALLGIT_TEST_PIPE").as_deref() {
            Ok("hold") => thread::sleep(Duration::from_secs(5)),
            Ok("parent") => {
                // This child deliberately outlives its parent and inherits
                // both output handles. The job owns the entire test tree.
                drop(helper("hold").spawn().unwrap());
            }
            _ => {}
        }
    }

    #[test]
    fn pull_local_commands_finish_after_deadline_and_stop() {
        let tmp = tempfile::tempdir().unwrap();
        let git = Git::new(tmp.path().to_owned());
        git.read(&["init", "-q", "-b", "main"]).unwrap();
        git.read(&[
            "-c",
            "user.name=test",
            "-c",
            "user.email=a@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "base",
        ])
        .unwrap();
        for command in ["merge", "rebase"] {
            let git = Git::new(tmp.path().to_owned());
            let args = [command, "HEAD"];
            let child = git.start(&args, false).unwrap();
            git.cancel.store(true, Ordering::Relaxed);
            let (status, _, err) = git
                .collect(
                    child,
                    &args,
                    None,
                    |pipe| read_pipe(pipe, 4096, true).map_err(|e| e.to_string()),
                    Duration::ZERO,
                )
                .unwrap();
            assert!(status.success(), "{}", String::from_utf8_lossy(&err));
            assert!(!git.root.join(".git/index.lock").exists());
        }
    }

    #[test]
    fn deadline_and_stop_cover_inherited_pipes_after_parent_exit() {
        for stop in [false, true] {
            let git = Git::default();
            let child = helper("parent")
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let timeout = if stop {
                Duration::from_secs(8)
            } else {
                Duration::from_millis(700)
            };
            if stop {
                let flag = git.cancel.clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(500));
                    flag.store(true, Ordering::Relaxed);
                });
            }
            let start = Instant::now();
            let err = git
                .collect(
                    child,
                    &["fetch"],
                    None,
                    |mut pipe| {
                        std::io::copy(&mut pipe, &mut std::io::sink()).map_err(|e| e.to_string())
                    },
                    timeout,
                )
                .unwrap_err();
            println!("stop={stop}, elapsed={:?}", start.elapsed());
            assert!(err.contains(if stop { "中止" } else { "超时" }));
            assert!(start.elapsed() < Duration::from_secs(3));
        }
    }
}
