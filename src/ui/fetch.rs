use super::*;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

#[derive(Default)]
pub struct AutoFetch {
    running: Option<Task>,
}

struct Task {
    root: PathBuf,
    fetch: bool,
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<git::Result<usize>>,
}

impl Drop for Task {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl AutoFetch {
    pub fn tick(&mut self, ui: &mut Ui<'_>, s: &mut State, other: &mut [State], modal: bool) {
        let minutes = s.settings.fetch_minutes;
        if !s.ready() || s.suspended() {
            self.running = None;
            return;
        }
        if self.running.as_ref().is_some_and(|task| {
            (task.fetch && minutes == 0)
                || (task.root == s.repo.root && s.network_running())
                || (task.root != s.repo.root && !other.iter().any(|t| t.repo.root == task.root))
        }) {
            self.running = None;
        }
        if modal || s.busy() || s.picking_folder || s.conflict_dirty() {
            return;
        }
        let now = ui.elapsed();
        let interval = Duration::from_secs(minutes as u64 * 60);
        if let Some(task) = &self.running {
            match task.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Ok(Ok(_)) if task.root == s.repo.root && task.fetch => s.refresh(),
                Ok(Ok(behind)) => {
                    if let Some(tab) = other.iter_mut().find(|t| t.repo.root == task.root) {
                        Arc::make_mut(&mut tab.repo.status).behind = behind;
                        ui.request_repaint();
                    }
                }
                _ if task.fetch => {
                    let name = task.root.file_name().unwrap_or_default().to_string_lossy();
                    ui.toast(format_args!(
                        "「{name}」自动获取未完成，可手动获取以检查远程连接。"
                    ));
                }
                _ => {}
            }
            if task.fetch
                && let Some(tab) = std::iter::once(&mut *s)
                    .chain(other.iter_mut())
                    .find(|tab| tab.repo.root == task.root)
            {
                tab.next_fetch = Some(now + interval);
            }
            self.running = None;
        }
        for tab in std::iter::once(s).chain(other) {
            // A restored tab may never be preloaded. Read only its tracking ref once.
            let local = tab.restoring() && tab.next_fetch.is_none();
            let cold = tab.restoring() || tab.suspended();
            if !local && (minutes == 0 || (!cold && tab.repo.remotes.is_empty())) {
                continue;
            }
            let due = *tab.next_fetch.get_or_insert(now + interval);
            if !local && now < due {
                ui.request_repaint_after(due - now);
                continue;
            }
            tab.next_fetch = Some(now + interval);
            self.start(ui, tab, !local);
            break;
        }
    }

    fn start(&mut self, ui: &Ui<'_>, s: &State, fetch: bool) {
        let remote = s
            .repo
            .push_target()
            .map(|(r, _)| r)
            .or_else(|| {
                s.repo
                    .remotes
                    .iter()
                    .find(|r| *r == "origin")
                    .map(String::as_str)
            })
            .or_else(|| s.repo.remotes.first().map(String::as_str))
            .map(str::to_owned);
        let git = Git::configured(s.repo.root.clone(), s.settings.clone());
        let (tx, rx) = mpsc::channel();
        self.running = Some(Task {
            root: git.root.clone(),
            fetch,
            cancel: git.cancel.clone(),
            rx,
        });
        let wake = ui.waker();
        thread::spawn(move || {
            let result = (|| {
                if !git.root.join(".git").exists() {
                    return Err("仓库已关闭".into());
                }
                if fetch {
                    let mut args = vec![
                        "fetch",
                        "--no-write-fetch-head",
                        "--no-recurse-submodules",
                        "--no-auto-maintenance",
                    ];
                    match remote.as_deref() {
                        Some(name) => args.extend(["--", name]),
                        None if git.text(&["remote"])?.is_empty() => return Ok(0),
                        None => {}
                    }
                    git.read(&args)?;
                }
                let tracking = git.text(&[
                    "for-each-ref",
                    "--format=%(if)%(HEAD)%(then)%(upstream:track,nobracket)%(end)",
                    "refs/heads",
                ])?;
                Ok(tracking
                    .split_once("behind ")
                    .and_then(|(_, n)| n.parse().ok())
                    .unwrap_or(0))
            })();
            let _ = tx.send(result);
            wake.wake();
        });
    }
}
