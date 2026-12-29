mod branches;
mod conflict;
mod dialogs;
mod files;
mod history;
mod preferences;
mod remotes;
mod stash;

use smallgit::git::*;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "smallgit-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        #[cfg(target_os = "macos")]
        let root = root.canonicalize().unwrap();
        let this = Self(root);
        this.init("示例 repo");
        this
    }
    fn init(&self, name: &str) -> Git {
        let root = self.0.join(name);
        fs::create_dir(&root).unwrap();
        let repo = Git::new(root);
        assert!(
            Command::new("git")
                .current_dir(&repo.root)
                .args(["init", "-q", "-b", "main"])
                .status()
                .unwrap()
                .success()
        );
        for (key, value) in [
            ("user.name", "测试"),
            ("user.email", "test@example.invalid"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "false"),
            ("core.hooksPath", "disabled-hooks"),
            ("core.fsmonitor", "false"),
        ] {
            repo.read(&["config", "--local", key, value]).unwrap();
        }
        repo
    }
    fn repo(&self) -> Git {
        Git::new(self.0.join("示例 repo"))
    }
}
fn write(g: &Git, name: &str, s: &str) {
    fs::write(g.root.join(name), s).unwrap();
}
fn act(g: &Git, a: Action) {
    g.execute(&g.status().unwrap().head, &a).unwrap();
}
fn stage(g: &Git, add: bool) {
    act(g, Action::Stage { file: None, add });
}
fn commit(g: &Git, msg: &str) {
    let index = g.status().unwrap().index;
    act(
        g,
        Action::Commit {
            options: Default::default(),
            message: msg.to_string(),
            index,
        },
    );
}
fn change(g: &Git, path: &str, s: &str) {
    write(g, path, s);
    stage(g, true);
    commit(g, s);
}
fn switch(g: &Git, name: &str, create: bool) {
    act(
        g,
        Action::Switch {
            branch: name.into(),
            create,
        },
    );
}

fn reference(g: &Git, key: &str) -> Reference {
    g.load(Scope::default())
        .unwrap()
        .refs
        .into_iter()
        .find(|r| r.key == key)
        .unwrap()
}
