use super::*;

fn open(g: &Git, width: f32, height: f32) -> WindowTest {
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(width, height, 1.).unwrap(),
    };
    w.wait();
    w
}

#[test]
fn toolbar_and_repository_dialogs() {
    let (tmp, g) = fixture();
    prepare(&g);
    let origin = tmp.0.join("origin.git");
    g.read(&["init", "--bare", "-b", "main", origin.to_str().unwrap()])
        .unwrap();
    g.read(&["remote", "add", "origin", origin.to_str().unwrap()])
        .unwrap();
    g.read(&["push", "-u", "origin", "main"]).unwrap();
    let mut w = open(&g, 1400., 860.);
    for (name, shot, button) in [
        ("拉取", "pull", "拉取"),
        ("推送", "push", "推送"),
        ("分支", "branch", "创建分支"),
        ("丢弃", "discard-files", "丢弃更改"),
        ("仓库设置", "repository", "确定"),
    ] {
        w.click_control(Role::Label, name);
        w.settle();
        w.screenshot(shot);
        let rect = w.control_rect(Role::Button, button, 0);
        assert!(rect.y0 > 130. && rect.y1 < 615., "{rect:?}");
        w.click_control(Role::Button, "取消");
        w.settle();
    }
    w.screen = Offscreen::new(960., 620., 1.25).unwrap();
    w.frame();
    w.frame();
    w.click_control(Role::Label, "丢弃");
    w.settle();
    w.screenshot("discard-small");
    w.click_control(Role::Button, "丢弃更改");
    w.settle();
    w.screenshot("confirm-discard");
    w.click_control(Role::Button, "确认丢弃");
    assert_eq!(g.status().unwrap().work.len(), 2);
    assert_eq!(g.status().unwrap().staged.len(), 1);
    assert!(g.root.join("说明.txt").exists());
}

#[test]
fn pull_badge_updates_on_fetch_and_disappears_after_pull() {
    let (_tmp, g) = fixture();
    let (_other_tmp, other) = fixture();
    let change = |name: &str| {
        other
            .read(&["commit", "--allow-empty", "-qm", name])
            .unwrap();
    };
    change("first");
    g.read(&["remote", "add", "origin", other.root.to_str().unwrap()])
        .unwrap();
    g.read(&["fetch", "origin"]).unwrap();
    g.read(&["switch", "-C", "main", "origin/main"]).unwrap();
    let mut w = open(&g, 1100., 680.);
    let red = |w: &WindowTest| {
        w.screen
            .snapshot()
            .pixels
            .chunks(1100)
            .skip(63)
            .take(50)
            .any(|row| row[92..158].iter().any(|c| c & 0xffffff == 0xd62839))
    };
    assert!(!red(&w));
    change("second");
    change("third");
    other.read(&["branch", "feature/test"]).unwrap();
    w.click_control(Role::Label, "拉取");
    w.click_control(Role::Button, "刷新");
    assert_eq!(w.app.state.repo.status.behind, 2);
    w.click_control(Role::ComboBox, "要拉取的远程分支");
    w.settle();
    w.screenshot("pull-options");
    w.click_control(Role::ListBoxOption, "feature/test");
    w.ctx.input.text.push_str("not-a-branch");
    w.frame();
    let tree = w.ctx.accessibility();
    assert!(tree.nodes.iter().any(|(_, n)| n.role() == Role::ComboBox
        && n.label() == Some("要拉取的远程分支")
        && n.value() == Some("feature/test")));
    assert!(!tree.nodes.iter().any(|(_, n)| n.role() == Role::TextInput));
    w.click_control(Role::Button, "取消");
    w.settle();
    assert!(red(&w));
    let n = w.control_rect(Role::Label, "2", 0);
    assert!(
        n.y0 > 62. && n.y0 < 93. && n.x0 > 94. && n.x0 < 159.,
        "{n:?}"
    );
    w.screenshot("pull-badge");
    w.click_control(Role::Label, "拉取");
    w.screenshot("pull-ready");
    w.click_control(Role::Button, "拉取");
    w.settle();
    assert_eq!(w.app.state.repo.status.behind, 0);
    assert!(!red(&w));
    assert_eq!(
        g.status().unwrap().head.oid,
        other.status().unwrap().head.oid
    );
}

#[test]
fn repository_edits_are_deferred_and_new_branches_can_stay_unchecked() {
    let (tmp, g) = fixture();
    g.read(&["commit", "--allow-empty", "-qm", "base"]).unwrap();
    let origin = tmp.0.join("origin.git");
    g.read(&[
        "init",
        "-q",
        "--bare",
        "-b",
        "main",
        origin.to_str().unwrap(),
    ])
    .unwrap();
    let mut w = open(&g, 960., 620.);
    w.click_control(Role::Label, "推送");
    w.click_control(Role::Button, "仓库设置");
    w.click_control(Role::Button, "添加");
    w.settle();
    w.click_control(Role::TextInput, "远程路径");
    w.ctx.input.text.push_str(origin.to_str().unwrap());
    w.frame();
    w.click_control(Role::Button, "保存");
    w.settle();
    assert!(g.text(&["remote"]).unwrap().is_empty());
    w.click_control(Role::Button, "高级");
    w.screenshot("repository-advanced");
    w.click_control(Role::Button, "确定");
    assert_eq!(w.app.state.repo.remotes, ["origin"]);
    w.click_control(Role::Label, "分支");
    w.ctx.input.text.push_str("test/branch");
    w.frame();
    w.click_control(Role::CheckBox, "检出新分支");
    w.click_control(Role::Button, "创建分支");
    assert_eq!(w.app.state.repo.current().branch, "main");
    assert!(
        g.text(&["rev-parse", "--verify", "refs/heads/test/branch"])
            .is_ok()
    );
    w.click_control(Role::Label, "推送");
    w.click_control(Role::CheckBox, "选中所有");
    w.click_control(Role::Button, "推送");
    assert_eq!(w.app.state.repo.status.upstream, "origin/main");
    assert!(
        g.text(&["rev-parse", "--verify", "refs/remotes/origin/test/branch"])
            .is_ok()
    );
    w.click_control(Role::Label, "仓库设置");
    w.click_control(Role::Label, "origin");
    w.click_control(Role::Button, "移除");
    w.click_control(Role::Button, "取消");
    assert_eq!(g.text(&["remote"]).unwrap(), "origin");
}

#[test]
fn pull_without_fetched_refs_needs_refresh() {
    let (_tmp, g) = fixture();
    g.read(&["commit", "--allow-empty", "-qm", "base"]).unwrap();
    g.read(&["remote", "add", "origin", g.root.to_str().unwrap()])
        .unwrap();
    let mut w = open(&g, 960., 620.);
    let terminal = w.control_rect(Role::Label, "Git 命令行", 0);
    let folder = w.control_rect(Role::Label, "文件夹", 0);
    assert!(terminal.x1 < folder.x0);
    assert!(w.control_rect(Role::Label, "打开仓库", 0).x1 <= 960.);
    w.click_control(Role::Label, "拉取");
    let disabled = |w: &WindowTest, role, title: &str| {
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.role() == role && n.label() == Some(title) && n.is_disabled())
    };
    assert!(disabled(&w, Role::ComboBox, "要拉取的远程分支"));
    assert!(disabled(&w, Role::Button, "拉取"));
    w.click_control(Role::Button, "刷新");
    assert!(!disabled(&w, Role::ComboBox, "要拉取的远程分支"));
    assert!(!disabled(&w, Role::Button, "拉取"));
}

#[test]
fn stash_resets_options_on_cancel_and_stashes_only_selected_files() {
    let (_tmp, g) = fixture();
    g.read(&["commit", "--allow-empty", "-qm", "base"]).unwrap();
    fs::write(g.root.join("first.txt"), "one").unwrap();
    fs::write(g.root.join("second.txt"), "two").unwrap();
    let mut w = open(&g, 1100., 680.);
    w.click_control(Role::Label, "second.txt");
    w.click_control(Role::Label, "贮藏");
    w.click_control(Role::CheckBox, "所有");
    w.settle();
    w.screenshot("stash-all");
    w.click_control(Role::Button, "取消");
    w.click_control(Role::Label, "贮藏");
    assert!(
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.role() == Role::Button && n.label() == Some("确定") && n.is_disabled())
    );
    w.click_control(Role::CheckBox, "已暂存文件 / 选中的文件");
    w.click_control(Role::Button, "确定");
    assert!(g.root.join("first.txt").is_file());
    assert!(!g.root.join("second.txt").exists());
}

#[test]
fn external_tools_use_native_paths_for_the_active_repository() {
    let (tmp, g) = fixture();
    let install = tmp.0.join("Git for Windows");
    let bash = install.join("git-bash.exe");
    fs::create_dir_all(install.join("cmd")).unwrap();
    fs::write(&bash, []).unwrap();
    let git_exe = install.join("cmd/git.exe");
    fs::write(&git_exe, []).unwrap();
    let other = tmp.0.join("另一个 仓库 & tools");
    g.read(&["init", "-q", "-b", "main", other.to_str().unwrap()])
        .unwrap();
    fs::create_dir(other.join("src")).unwrap();
    let mut w = open(&g, 1100., 680.);
    w.app.state.open_path(other.join("src"));
    w.wait();
    for expected in [other, g.root] {
        let mut active = Git::new(w.app.state.repo.root.clone());
        let cfg = Arc::make_mut(&mut active.settings);
        cfg.git_path = git_exe.to_str().unwrap().to_owned();
        cfg.terminal = smallgit::settings::Terminal::Custom;
        cfg.terminal_path = "test-terminal.exe".to_owned();
        let cmd = external::folder(&active).unwrap();
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), [expected.as_os_str()]);
        let cmd = external::terminal(&active).unwrap();
        assert_eq!(cmd.get_program(), "test-terminal.exe");
        assert_eq!(
            cmd.get_current_dir().unwrap().as_os_str(),
            expected.as_os_str()
        );
        let cmd = external::git_bash(&active).unwrap();
        assert_eq!(cmd.get_program(), bash.as_os_str());
        assert_eq!(cmd.get_current_dir(), Some(expected.as_path()));
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            [std::ffi::OsString::from(format!(
                "--cd={}",
                expected.display()
            ))]
        );
        w.click(50., 45.);
    }
}
