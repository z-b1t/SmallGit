use gittools::git::*;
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
            "gittools-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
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

#[test]
fn unborn_mixed_rename_and_binary() {
    let t = Fixture::new();
    let g = t.repo();
    assert!(g.load(Scope::default()).unwrap().log.is_empty());
    let name = "背包 [1].txt";
    write(&g, name, "one\n");
    let status = g.status().unwrap();
    assert_eq!(g.patch(&Source::Work, &status.work[0]).unwrap().adds, 1);
    stage(&g, true);
    assert_eq!(
        g.patch(&Source::Index, &g.status().unwrap().staged[0])
            .unwrap()
            .adds,
        1
    );
    stage(&g, false);
    assert_eq!(fs::read_to_string(g.root.join(name)).unwrap(), "one\n");
    stage(&g, true);
    commit(&g, "初始提交");
    let head = g.status().unwrap().head;
    let root = g.files(&head.oid, None).unwrap();
    assert_eq!(root[0].path, name);
    assert_eq!(
        g.patch(
            &Source::History {
                oid: head.oid.clone(),
                parent: None
            },
            &root[0]
        )
        .unwrap()
        .adds,
        1
    );
    write(&g, name, "two\n");
    write(&g, "背包 1.txt", "not selected");
    let f = g
        .status()
        .unwrap()
        .work
        .into_iter()
        .find(|x| x.path == name)
        .unwrap();
    act(
        &g,
        Action::Stage {
            file: Some(f),
            add: true,
        },
    );
    write(&g, name, "three\n");
    let s = g.status().unwrap();
    assert_eq!(s.staged.len(), 1);
    let w = s.work.iter().find(|x| x.path == name).unwrap();
    assert_eq!(
        g.patch(&Source::Work, w)
            .unwrap()
            .lines
            .last()
            .unwrap()
            .text,
        "three"
    );
    assert_eq!(
        g.patch(&Source::Index, &s.staged[0])
            .unwrap()
            .lines
            .last()
            .unwrap()
            .text,
        "two"
    );
    commit(&g, "仅暂存\n\n提交正文");
    assert_eq!(g.text(&["show", &format!("HEAD:{name}")]).unwrap(), "two");
    assert_eq!(fs::read_to_string(g.root.join(name)).unwrap(), "three\n");
    stage(&g, true);
    commit(&g, "全部");
    g.read(&["mv", "--", name, "重命名.txt"]).unwrap();
    let r = g.status().unwrap().staged.remove(0);
    assert_eq!(r.old.as_deref(), Some(name));
    act(
        &g,
        Action::Stage {
            file: Some(r),
            add: false,
        },
    );
    assert!(g.status().unwrap().staged.is_empty());
    assert!(g.root.join("重命名.txt").exists());
    fs::write(g.root.join("binary.bin"), [0, 1, 5, 8]).unwrap();
    let b = g
        .status()
        .unwrap()
        .work
        .into_iter()
        .find(|f| f.path == "binary.bin")
        .unwrap();
    assert!(g.patch(&Source::Work, &b).unwrap().note.contains("二进制"));
}

#[test]
fn branches_merge_history_and_stale_guard() {
    let t = Fixture::new();
    let g = t.repo();
    change(&g, "file", "base");
    let old = g.status().unwrap().head;
    switch(&g, "feature/ui", true);
    change(&g, "feat", "功能");
    switch(&g, "main", false);
    change(&g, "file", "next");
    assert!(
        g.execute(
            &old,
            &Action::Switch {
                branch: "feature/ui".into(),
                create: false
            }
        )
        .is_err()
    );
    g.read(&["merge", "--no-ff", "-m", "merge", "feature/ui"])
        .unwrap();
    g.read(&["tag", "v1"]).unwrap();
    let data = g.load(Scope::default()).unwrap();
    assert_eq!(data.log.len(), 4);
    assert_eq!(data.log[0].parents.len(), 2);
    assert_eq!(data.log[0].graph.edges.len(), 2);
    assert_eq!(data.log[0].labels.len(), 2);
    let top = &data.log[0];
    let files = g.files(&top.oid, Some(&top.parents[0])).unwrap();
    assert_eq!(files[0].path, "feat");
    let page = g
        .load(Scope {
            count: 2,
            ..Default::default()
        })
        .unwrap();
    assert!(page.more);
    assert_eq!(page.log[1].graph.edges, data.log[1].graph.edges);
    let feature = g
        .load(Scope {
            reference: Some("refs/heads/feature/ui".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(feature.log.len(), 2);
    write(&g, "file", "other");
    stage(&g, true);
    let s = g.status().unwrap();
    write(&g, "file", "other2");
    stage(&g, true);
    assert!(
        g.execute(
            &s.head,
            &Action::Commit {
                message: "bad".into(),
                index: s.index
            }
        )
        .is_err()
    );
    assert_eq!(g.status().unwrap().head, s.head);
}

#[test]
fn local_remote_fast_forward_and_reject_divergence() {
    let t = Fixture::new();
    let a = t.repo();
    let b = t.init("clone");
    let bare = t.0.join("remote.git");
    assert!(
        Command::new("git")
            .args(["init", "-q", "--bare", "-b", "main"])
            .arg(&bare)
            .status()
            .unwrap()
            .success()
    );
    for g in [&a, &b] {
        g.read(&["remote", "add", "origin", bare.to_str().unwrap()])
            .unwrap();
    }
    let remote = |g: &Git, kind: Network| {
        g.execute(
            &g.status().unwrap().head,
            &Action::Remote {
                kind,
                remote: "origin".into(),
                branch: "main".into(),
            },
        )
    };
    change(&a, "a", "a");
    remote(&a, Network::Push).unwrap();
    remote(&b, Network::Fetch).unwrap();
    b.read(&["switch", "-C", "main", "origin/main"]).unwrap();
    change(&b, "b", "b");
    remote(&b, Network::Push).unwrap();
    remote(&a, Network::Pull).unwrap();
    assert!(a.root.join("b").exists());
    change(&a, "aa", "aa");
    change(&b, "bb", "bb");
    remote(&b, Network::Push).unwrap();
    let before = a.status().unwrap().head;
    assert!(remote(&a, Network::Push).is_err());
    assert!(remote(&a, Network::Pull).is_err());
    assert_eq!(before, a.status().unwrap().head);
}

#[test]
fn detached_worktree_and_conflict_are_separate() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "story.txt", "base\n");
    let other = tmp.0.join("linked");
    g.read(&[
        "worktree",
        "add",
        "--detach",
        other.to_str().unwrap(),
        "HEAD",
    ])
    .unwrap();
    let linked = Git::new(other);
    assert!(linked.root.join(".git").is_file());
    let data = linked.load(Scope::default()).unwrap();
    assert!(data.current().branch.is_empty());
    assert_eq!(data.log.len(), 1);
    switch(&g, "feature", true);
    change(&g, "story.txt", "feature\n");
    switch(&g, "main", false);
    change(&g, "story.txt", "main\n");
    assert!(g.read(&["merge", "--no-edit", "feature"]).is_err());
    let status = g.status().unwrap();
    assert_eq!(status.conflicts, 1);
    assert_eq!(status.work[0].code, 'U');
    assert!(
        g.patch(&Source::Work, &status.work[0])
            .unwrap()
            .note
            .contains("冲突")
    );
    assert!(
        g.execute(
            &status.head,
            &Action::Stage {
                file: None,
                add: true
            }
        )
        .is_err()
    );
    assert!(linked.status().unwrap().work.is_empty());
    assert_eq!(
        fs::read_to_string(linked.root.join("story.txt")).unwrap(),
        "base\n"
    );
}

#[test]
fn large_log_pages_keep_the_same_graph() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let mut data = String::new();
    for n in 0..3000 {
        let msg = format!("提交 {n}");
        data.push_str(&format!("commit refs/heads/main\ncommitter Test <test@example.invalid> {} +0000\ndata {}\n{msg}\n\n",1700000000+n,msg.len()));
    }
    g.run(
        &["fast-import", "--quiet"],
        Some(data.as_bytes()),
        1024,
        false,
    )
    .unwrap();
    let first = g.load(Scope::default()).unwrap();
    assert!(first.more);
    assert_eq!(first.log.len(), PAGE);
    assert_eq!(first.log[0].subject, "提交 2999");
    let all = g
        .load(Scope {
            count: 3000,
            ..Scope::default()
        })
        .unwrap();
    assert_eq!(all.log.len(), 3000);
    assert!(!all.more);
    assert_eq!(
        first.log[PAGE - 1].graph.edges,
        all.log[PAGE - 1].graph.edges
    );
    assert_eq!(first.log[PAGE - 1].parents[0], all.log[PAGE].oid);
}

#[test]
fn line_numbers_restart_at_each_hunk() {
    let patch = Patch::parse(
        b"@@ -1,2 +1 @@\n-a\n b\n@@ -32 +31,2 @@\n c\n+++new\n\\ No newline at end of file\n",
    );
    assert_eq!((patch.adds, patch.dels), (1, 1));
    assert_eq!(
        (patch.lines[4].old, patch.lines[4].new),
        (Some(32), Some(31))
    );
    assert_eq!(patch.lines[5].text, "++new");
    assert_eq!(patch.lines[5].new, Some(32));
    assert_eq!(patch.lines[6].new, None);
    assert!(
        Patch::parse(&vec![b'a'; 2 * 1024 * 1024 + 1])
            .note
            .contains("2 MiB")
    );
}
