use std::{
    io::{Read, Write},
    path::PathBuf,
    process::Stdio,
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
        }
    }
    pub fn read(&self, args: &[&str]) -> Result<Vec<u8>> {
        self.run(args, None, LIMIT, false)
    }
    pub fn text(&self, args: &[&str]) -> Result<String> {
        let bytes = self.read(args)?;
        Ok(String::from_utf8(bytes)
            .map_err(|_| "Git 返回了不支持的路径编码")?
            .trim_end_matches(['\r', '\n'])
            .to_owned())
    }
    pub fn run(
        &self,
        args: &[&str],
        input: Option<&[u8]>,
        limit: usize,
        allow_exit_one: bool,
    ) -> Result<Vec<u8>> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("已取消操作".into());
        }
        #[cfg(not(target_os = "macos"))]
        let mut cmd = Command::new(self.settings.git_program());
        #[cfg(target_os = "macos")]
        let mut cmd = self.command()?;
        if args.first() == Some(&"fetch") && args.contains(&"--no-write-fetch-head") {
            cmd.env("GCM_INTERACTIVE", "Never")
                .env("GIT_ASKPASS", "")
                .env("SSH_ASKPASS", "");
        }
        if args.first() == Some(&"clone") {
            cmd.env("GIT_ALLOW_PROTOCOL", "https:ssh:file");
        }
        // stash push -u uses an internal :/ pathspec to clean up the files it saved.
        // No stash operation accepts a user pathspec here.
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
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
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
        let mut child = cmd.spawn().map_err(|e| {
            #[cfg(target_os = "macos")]
            if self.settings.git_path.is_empty() {
                Self::reset_auto_git();
            }
            format!("无法启动 Git，请检查 Git 是否已安装及仓库路径是否有效。{e}")
        })?;
        #[cfg(windows)]
        let group = process_group::attach(&child);
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        // Only read-only previews may close stdout early. Writers and their
        // hooks must be allowed to finish even if their output is oversized.
        let preview = limit == PATCH_LIMIT && matches!(args.first(), Some(&"diff" | &"diff-tree"));
        let stdout = thread::spawn(move || read_pipe(out, limit, !preview));
        let stderr = thread::spawn(move || read_pipe(err, 64 * 1024, true));
        let start = Instant::now();
        let timeout = if args.first() == Some(&"--version") {
            5
        } else if args.first() == Some(&"clone") {
            900
        } else if matches!(args.first(), Some(&"fetch" | &"pull" | &"push")) {
            300
        } else {
            120
        };
        let (status, sent) = thread::scope(|threads| {
            let writer = input.map(|data| {
                let mut pipe = child.stdin.take().unwrap();
                threads.spawn(move || pipe.write_all(data))
            });
            let status = loop {
                if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                    break status;
                }
                let cancelled = self.cancel.load(Ordering::Relaxed);
                // Most superseded local reads exit before starting a process-tree
                // killer would finish. No further commands will be started.
                let grace = matches!(
                    args.first(),
                    Some(&"log" | &"diff" | &"diff-tree" | &"status")
                ) && start.elapsed() < Duration::from_millis(100);
                if (cancelled && !grace) || start.elapsed() > Duration::from_secs(timeout) {
                    #[cfg(windows)]
                    if !group.as_ref().is_some_and(process_group::stop) {
                        use std::os::windows::process::CommandExt;
                        let _ = Command::new("taskkill.exe")
                            .args(["/PID", &child.id().to_string(), "/T", "/F"])
                            .creation_flags(0x08000000)
                            .output();
                    }
                    #[cfg(target_os = "macos")]
                    super::macos::stop(&child);
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(if cancelled {
                        "已请求中止。请刷新并检查仓库状态。"
                    } else {
                        "Git 操作超时，请检查网络、凭据或仓库状态。"
                    }
                    .into());
                }
                wait_for_exit(&child);
            };
            let sent = match writer {
                Some(writer) => writer.join().map_err(|_| "写入 Git 输入失败")?,
                None => Ok(()),
            };
            Ok::<_, String>((status, sent))
        })?;
        #[cfg(target_os = "macos")]
        super::macos::finish_pipes(&stdout, &stderr)?;
        let out = stdout
            .join()
            .map_err(|_| "读取 Git 输出失败")?
            .map_err(|e| e.to_string())?;
        let err = stderr
            .join()
            .map_err(|_| "读取 Git 错误信息失败")?
            .map_err(|e| e.to_string())?;
        if preview && out.len() > limit {
            return Ok(out);
        }
        if !(status.success() || allow_exit_one && status.code() == Some(1)) {
            let detail = message(if err.is_empty() { &out } else { &err });
            return Err(format!(
                "git {} 执行失败。{}",
                args[0],
                if detail.is_empty() {
                    status.to_string()
                } else {
                    detail
                }
            ));
        }
        sent.map_err(|e| e.to_string())?;
        if out.len() > limit && limit != PATCH_LIMIT {
            return Err("Git 输出过大，请缩小仓库或历史范围后重试".into());
        }
        Ok(out)
    }
}
