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
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<git::Result<()>>,
}

impl Drop for Task {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl AutoFetch {
    pub fn tick(&mut self, ui: &mut Ui<'_>, s: &mut State, modal: bool) {
        let minutes = s.settings.fetch_minutes;
        if minutes == 0 || !s.ready() || s.suspended() || s.network_running() {
            self.running = None;
            s.next_fetch = None;
            return;
        }
        if self.running.as_ref().is_some_and(|t| t.root != s.repo.root) {
            self.running = None;
        }
        if modal || s.busy() || s.picking_folder {
            return;
        }
        if let Some(task) = &self.running {
            match task.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Ok(Ok(())) => s.refresh(),
                _ => {
                    ui.toast("自动获取未完成，可手动获取以检查远程连接。");
                }
            }
            self.running = None;
            s.next_fetch = None;
        }
        if s.repo.remotes.is_empty() {
            return;
        }
        let now = ui.elapsed();
        let interval = Duration::from_secs(minutes as u64 * 60);
        let due = *s.next_fetch.get_or_insert(now + interval);
        if now < due {
            ui.request_repaint_after(due - now);
            return;
        }
        let Some(remote) = s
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
            .filter(|r| !r.starts_with('-'))
        else {
            return;
        };
        let remote = remote.to_owned();
        let git = Git::configured(s.repo.root.clone(), s.settings.clone());
        let (tx, rx) = mpsc::channel();
        self.running = Some(Task {
            root: git.root.clone(),
            cancel: git.cancel.clone(),
            rx,
        });
        let wake = ui.waker();
        thread::spawn(move || {
            let result = git
                .read(&[
                    "fetch",
                    "--no-write-fetch-head",
                    "--no-recurse-submodules",
                    "--no-auto-maintenance",
                    "--",
                    &remote,
                ])
                .map(|_| ());
            let _ = tx.send(result);
            wake.wake();
        });
    }
}
