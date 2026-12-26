use super::*;
use crate::ui::state::TabTask;
use std::{collections::VecDeque, path::Path, time::Duration};

// Never evict a previously visited tab just to display an unvisited one.
// Small sessions can warm every tab, with a separate budget for first visits.
const START_DELAY: Duration = Duration::from_millis(32);

#[derive(Default)]
pub(super) struct Queue {
    scheduled: bool,
    start_at: Option<Duration>,
    pending: Option<VecDeque<PathBuf>>,
    running: Option<TabTask>,
}

impl Queue {
    pub fn schedule(&mut self) {
        self.scheduled = true;
    }

    pub fn take(&mut self, path: &Path) -> Option<TabTask> {
        if self
            .running
            .as_ref()
            .is_some_and(|task| library::same_path(&task.root, path))
        {
            return self.running.take();
        }
        None
    }

    pub fn cancel(&mut self, path: &Path) {
        if let Some(task) = self.take(path) {
            task.cancel();
        }
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        if let Some(task) = self.running.take() {
            task.cancel();
        }
    }
}

impl Tabs {
    #[cfg(test)]
    pub(crate) fn preload_status(&self) -> (bool, Option<&Path>) {
        (
            self.preload.scheduled,
            self.preload.running.as_ref().map(|t| t.root.as_path()),
        )
    }

    pub fn preload(&mut self, ui: &mut Ui<'_>, current: &State) {
        if !current.settings.preload
            || !self.preload.scheduled
            || current.busy()
            || !current.ready()
        {
            return;
        }
        // Let the first complete workspace frame reach the window before even
        // collecting the background paths. Only foreground Git work runs during startup.
        let now = ui.elapsed();
        let start = *self.preload.start_at.get_or_insert(now + START_DELAY);
        if now < start {
            ui.request_repaint_after(start - now);
            return;
        }
        let pending = self.preload.pending.get_or_insert_with(|| {
            let mut roots: Vec<_> = self
                .other
                .iter()
                .enumerate()
                .filter(|(_, tab)| tab.restoring())
                .map(|(i, tab)| {
                    let index = i + usize::from(i >= self.active);
                    (index.abs_diff(self.active), tab.repo.root.clone())
                })
                .collect();
            roots.sort_by_key(|(distance, _)| *distance);
            roots.into_iter().map(|(_, root)| root).collect()
        });
        if let Some(task) = &self.preload.running {
            let Some(result) = task.poll() else { return };
            self.preload.running = None;
            // A failed background read must not interrupt the current repo.
            // Leave that tab cold so normal activation can retry it.
            if let Ok(result) = result
                && let Ok(TabData::Prepared(prepared)) = result.data
                && self.other.iter().map(|s| s.preload_bytes).sum::<usize>()
                    + prepared.preload_bytes
                    <= current.settings.preload_mib * 1024 * 1024
                && let Some(tab) = self
                    .other
                    .iter_mut()
                    .find(|s| s.restoring() && s.repo.root == result.root)
            {
                *tab = *prepared;
            }
        }
        // A full load already parallelizes independent Git commands. Only one
        // additional repository may be read in the background at a time.
        while let Some(root) = pending.pop_front() {
            if self
                .other
                .iter()
                .any(|s| s.restoring() && s.repo.root == root)
            {
                self.preload.running = Some(TabTask::start(
                    TabLoad {
                        root,
                        scope: current.settings.scope(),
                        preview: None,
                        preload: true,
                    },
                    ui,
                    current.settings.clone(),
                ));
                return;
            }
        }
        self.preload.scheduled = false;
    }
}

// Approximate the retained data, including the file order/search indices,
// strings and patch backing storage. Compute this on the worker, not in a frame.
pub(super) fn estimate_bytes(repo: &Repo, patch: &Patch) -> usize {
    let status = &repo.status;
    let files = status
        .work
        .iter()
        .chain(&status.staged)
        .map(|f| 128 + f.path.len() + f.old.as_ref().map_or(0, String::len))
        .sum::<usize>();
    let index = status
        .index
        .iter()
        .map(|(a, b, c)| 96 + a.len() + b.len() + c.len())
        .sum::<usize>();
    let refs = repo
        .refs
        .iter()
        .map(|r| 256 + r.key.len() + r.name.len() + r.oid.len() + r.upstream.len())
        .sum::<usize>();
    let history = repo
        .log
        .iter()
        .map(|c| {
            512 + c.oid.len()
                + c.subject.len()
                + c.search.len()
                + c.author.len()
                + c.parents.len() * 80
                + c.graph.edges.len() * 24
        })
        .sum::<usize>();
    let messages = repo.recent_messages.iter().map(String::len).sum::<usize>();
    let diff = patch
        .lines
        .iter()
        .map(|l| 128 + l.text.len() * 2)
        .sum::<usize>();
    4096 + files + index + refs + history + messages + diff
}
