use super::*;

#[test]
fn branch_and_pull_show_progress_and_release_the_workspace() {
    let (tmp, g) = fixture();
    fs::write(g.root.join("readme.md"), "demo\n").unwrap();
    g.read(&["add", "readme.md"]).unwrap();
    g.read(&["commit", "-qm", "初始化项目"]).unwrap();
    g.read(&["branch", "preview"]).unwrap();
    let origin = tmp.0.join("origin.git");
    g.read(&["init", "--bare", "-b", "main", origin.to_str().unwrap()])
        .unwrap();
    g.read(&["remote", "add", "origin", origin.to_str().unwrap()])
        .unwrap();
    g.read(&["push", "-u", "origin", "main"]).unwrap();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860., 1.).unwrap(),
    };
    w.wait();
    for (action, label, remote) in [
        (
            Action::Switch {
                branch: "preview".into(),
                create: false,
            },
            "切换分支",
            false,
        ),
        (
            Action::Remote {
                kind: Network::Pull,
                remote: "origin".into(),
                branch: "main".into(),
            },
            "下载远程更新",
            true,
        ),
    ] {
        w.app.state.request(Job::Write(action));
        w.ctx.input.shortcuts.push(Shortcut::command('w'));
        w.frame();
        assert!(w.app.state.locked());
        assert!(w.app.state.ready());
        assert_eq!(w.app.state.busy_label(), Some(label));
        let tree = w.ctx.accessibility();
        let node = tree
            .nodes
            .iter()
            .map(|(_, n)| n)
            .find(|n| n.role() == Role::ProgressIndicator)
            .expect("center spinner");
        assert_eq!(node.label(), Some(label));
        let rect = node.bounds().unwrap();
        assert!((rect.x0 - 700.).abs() < 132. && (rect.y0 - 430.).abs() < 36.);
        assert_eq!(
            tree.nodes.iter().any(|(_, n)| n.role() == Role::Button
                && n.label() == Some("停止")
                && n.bounds().is_some_and(|b| b.y0 < 500.)),
            remote
        );
        w.screenshot(if remote {
            "loading-pull"
        } else {
            "loading-branch"
        });
        if remote {
            let start = Instant::now();
            while w.app.state.network_running() {
                assert!(start.elapsed() < Duration::from_secs(30));
                std::thread::sleep(Duration::from_millis(10));
                w.frame();
            }
            assert_eq!(w.app.state.busy_label(), Some("快进本地分支"));
            assert!(w.app.state.writing());
            assert!(
                !w.ctx
                    .accessibility()
                    .nodes
                    .iter()
                    .any(|(_, n)| n.label() == Some("停止"))
            );
            w.app.state.stop();
            assert!(!w.app.state.stopping());
            w.screenshot("applying-pull");
        }
        w.wait();
        assert!(!w.app.state.locked());
        assert!(
            !w.ctx
                .accessibility()
                .nodes
                .iter()
                .any(|(_, n)| n.role() == Role::ProgressIndicator)
        );
        assert_eq!(w.app.state.repo.current().branch, "preview");
    }
}

#[test]
fn cancelled_pull_never_enters_local_phase() {
    let (tmp, g) = fixture();
    g.read(&["commit", "--allow-empty", "-qm", "base"]).unwrap();
    let other = tmp.0.join("origin");
    g.read(&["clone", "-q", ".", other.to_str().unwrap()])
        .unwrap();
    g.read(&["remote", "add", "origin", other.to_str().unwrap()])
        .unwrap();
    Git::new(other)
        .read(&[
            "-c",
            "user.name=test",
            "-c",
            "user.email=a@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "new",
        ])
        .unwrap();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1200., 800., 1.).unwrap(),
    };
    w.wait();
    let head = w.app.state.repo.current().clone();
    w.app.state.request(Job::Write(Action::Pull {
        remote: w.app.state.repo.urls[0].clone(),
        branch: "main".into(),
        options: git::PullOptions::new(git::PullMode::Rebase),
    }));
    w.frame();
    let start = Instant::now();
    while !g.root.join(".git/refs/remotes/origin/main").exists() {
        assert!(start.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(10));
    }
    w.app.state.stop();
    while w.app.state.busy() {
        assert!(start.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(10));
        w.frame();
    }
    assert!(!w.app.state.error.is_empty());
    assert_eq!(g.status().unwrap().head, head);
    assert!(!g.root.join(".git/index.lock").exists());
}

#[test]
#[ignore = "单独运行。其他测试启动的 Git 进程会阻止手动解锁"]
fn recover_index_lock_only_after_confirmation() {
    let (_tmp, g) = fixture();
    fs::write(g.root.join("staged"), "content").unwrap();
    g.read(&["add", "staged"]).unwrap();
    let index = g.root.join(".git/index");
    let original = fs::read(&index).unwrap();
    let lock = g.root.join(".git/index.lock");
    fs::write(&lock, "unfinished").unwrap();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1200., 800., 1.).unwrap(),
    };
    w.wait();
    #[cfg(not(target_os = "macos"))]
    {
        w.click_control(Role::Label, "仓库");
        w.click_control(Role::MenuItem, "处理残留索引锁…");
    }
    #[cfg(target_os = "macos")]
    {
        w.app
            .menu
            .pending
            .borrow_mut()
            .push_back(macos::Command::Tool(chrome::Tool::RecoverIndexLock));
        w.wait();
    }
    w.settle();
    w.screenshot("recover-index");
    w.click_control(Role::Button, "取消");
    assert!(lock.exists());
    let current = &w.app.state.repo.status;
    let snapshot = current.index_lock.clone().unwrap();
    let backup = lock.with_file_name(snapshot.backup_name());
    let recover = Action::RecoverIndexLock(snapshot);
    let mut active = Command::new("git")
        .args(["cat-file", "--batch"])
        .current_dir(&g.root)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let blocked = g.execute(&current.head, &recover);
    assert!(active.wait().unwrap().success());
    assert!(blocked.unwrap_err().contains("Git 进程"));
    let file = fs::File::open(&lock).unwrap();
    file.try_lock().unwrap();
    assert!(g.execute(&current.head, &recover).is_err());
    drop(file);
    fs::write(&lock, "changed").unwrap();
    assert!(g.execute(&current.head, &recover).is_err());
    assert!(!backup.exists());
    fs::write(g.root.join("pending"), "worktree").unwrap();
    w.app.state.request(Job::Write(Action::Stage {
        file: None,
        add: true,
    }));
    let start = Instant::now();
    while w.app.state.busy() {
        assert!(start.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(10));
        w.frame();
    }
    assert!(w.app.state.error.contains("index.lock"));
    w.settle();
    w.click_control(Role::Button, "处理残留索引锁…");
    let backup = lock.with_file_name(
        w.app
            .state
            .repo
            .status
            .index_lock
            .as_ref()
            .unwrap()
            .backup_name(),
    );
    w.click_control(Role::Button, "备份并解除锁定");
    assert_eq!(fs::read_to_string(backup).unwrap(), "changed");
    assert!(!lock.exists());
    assert!(w.app.state.repo.status.index_lock.is_none());
    assert_eq!(fs::read(index).unwrap(), original);
    assert_eq!(
        fs::read_to_string(g.root.join("pending")).unwrap(),
        "worktree"
    );
}
