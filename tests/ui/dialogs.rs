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

fn branch_menu(w: &mut WindowTest, name: &str) {
    let rect = w.control_rect(Role::Label, name, 0);
    assert!(rect.x0 < 206.);
    w.context(rect.x0 as f32 + 4., (rect.y0 + 8.) as f32);
}

fn has_text(w: &WindowTest, text: &str) -> bool {
    w.ctx
        .accessibility()
        .nodes
        .iter()
        .any(|(_, n)| n.value() == Some(text))
}

fn remote_window() -> (Fixture, Git, Git, WindowTest) {
    let (tmp, g) = fixture();
    g.read(&["commit", "--allow-empty", "-qm", "base"]).unwrap();
    let bare = tmp.0.join("team.git");
    let path = bare.to_str().unwrap();
    g.read(&["clone", "--bare", ".", path]).unwrap();
    g.read(&["remote", "add", "origin", path]).unwrap();
    g.read(&["fetch", "origin"]).unwrap();
    g.read(&["branch", "-u", "origin/main"]).unwrap();
    g.read(&["remote", "add", "team", path]).unwrap();
    g.read(&["switch", "-c", "source"]).unwrap();
    for name in ["a.txt", "b.txt"] {
        fs::write(g.root.join(name), format!("remote {name}\n")).unwrap();
    }
    g.read(&["add", "."]).unwrap();
    g.read(&["commit", "-qm", "changes"]).unwrap();
    g.read(&["push", "team", "source:refs/heads/feature/ui"])
        .unwrap();
    g.read(&["switch", "main"]).unwrap();
    let w = open(&g, 1100., 700.);
    (tmp, g, Git::new(bare), w)
}

#[test]
fn remote_menu_uses_clicked_row_and_requires_pull_confirmation() {
    let (_tmp, g, _, mut w) = remote_window();
    let before = g.status().unwrap().head;
    w.click_control(Role::Label, "origin/main");
    branch_menu(&mut w, "team/feature/ui");
    w.screenshot("remote-menu");
    let tree = w.ctx.accessibility();
    let items: Vec<_> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::MenuItem)
        .filter_map(|(_, n)| n.label())
        .collect();
    assert_eq!(
        items,
        [
            "检出 team/feature/ui...",
            "拉取 team/feature/ui 到当前分支",
            "与当前对比",
            "删除 team/feature/ui",
            "创建拉取请求...",
            "查看历史",
            "创建工作树…",
            "合并到当前分支…",
            "复制名称",
            "复制提交 ID",
        ]
    );
    assert!(
        tree.nodes
            .iter()
            .any(|(_, n)| n.label() == Some("创建拉取请求...") && n.is_disabled())
    );
    w.click_control(Role::MenuItem, "拉取 team/feature/ui 到当前分支");
    for selected in ["team", "feature/ui"] {
        assert!(
            w.ctx
                .accessibility()
                .nodes
                .iter()
                .any(|(_, n)| n.role() == Role::ComboBox && n.value() == Some(selected))
        );
    }
    w.click_control(Role::Button, "取消");
    w.settle();
    assert_eq!(g.status().unwrap().head, before);
    assert_eq!(w.app.state.repo.target().unwrap().name, "origin/main");
    branch_menu(&mut w, "team/feature/ui");
    w.click_control(Role::MenuItem, "拉取 team/feature/ui 到当前分支");
    w.click_control(Role::Button, "拉取");
    w.settle();
    assert_eq!(w.app.state.repo.current().branch, "main");
    assert_eq!(
        w.app.state.repo.current().oid,
        g.text(&["rev-parse", "source"]).unwrap()
    );
    assert_eq!(g.status().unwrap().upstream, "origin/main");
    branch_menu(&mut w, "main");
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("与当前对比"))
    );
}

#[test]
fn local_menu_deletes_only_the_confirmed_branch() {
    let (_tmp, g) = fixture();
    g.read(&["commit", "--allow-empty", "-qm", "base"]).unwrap();
    g.read(&["branch", "keep"]).unwrap();
    g.read(&["branch", "topic"]).unwrap();
    let mut w = open(&g, 1100., 700.);
    w.click_control(Role::Label, "keep");
    branch_menu(&mut w, "topic");
    w.click_control(Role::MenuItem, "删除本地分支…");
    w.click_control(Role::Button, "取消");
    w.settle();
    let key = "refs/heads/topic";
    assert!(g.text(&["rev-parse", "--verify", key]).is_ok());
    branch_menu(&mut w, "topic");
    w.click_control(Role::MenuItem, "删除本地分支…");
    w.click_nth(Role::Button, "删除分支", 1);
    assert!(g.text(&["rev-parse", "--verify", key]).is_err());
    assert!(!w.app.state.repo.refs.iter().any(|r| r.key == key));
    assert_eq!(w.app.state.repo.target().unwrap().name, "keep");
    assert_eq!(w.app.state.repo.current().branch, "main");
}

#[test]
fn worktree_from_local_branch_and_historical_commit() {
    let (tmp, g) = fixture();
    g.read(&["commit", "--allow-empty", "-qm", "初始提交"])
        .unwrap();
    let first = g.status().unwrap().head.oid;
    g.read(&["branch", "topic"]).unwrap();
    g.read(&["commit", "--allow-empty", "-qm", "新提交"])
        .unwrap();
    let mut w = open(&g, 1200., 760.);
    branch_menu(&mut w, "topic");
    w.click_control(Role::MenuItem, "创建工作树…");
    w.click_control(Role::Button, "创建");
    assert_eq!(w.app.state.repo.root, tmp.0.join("TapTap-topic"));
    assert_eq!(w.app.state.repo.current().branch, "topic");
    w.click(230., TAB_Y);
    let commit = w.control_rect(Role::Label, "初始提交", 0);
    w.context(commit.x0 as f32 + 5., commit.y0 as f32 + 5.);
    w.click_control(Role::MenuItem, "从此提交创建工作树…");
    w.click_control(Role::RadioButton, "分离 HEAD");
    w.click_control(Role::Button, "创建");
    assert_eq!(w.app.state.repo.current().oid, first);
    assert!(w.app.state.repo.current().branch.is_empty());
    assert_eq!(w.app.state.repo.worktrees.len(), 3);
}

#[test]
fn remote_worktree_tracks_the_selected_branch_without_switching_the_original() {
    let (tmp, g, _, mut w) = remote_window();
    branch_menu(&mut w, "team/feature/ui");
    w.click_control(Role::MenuItem, "创建工作树…");
    w.settle();
    w.click_control(Role::CheckBox, "创建后自动打开");
    w.click_control(Role::Button, "创建");
    assert_eq!(w.app.state.repo.root, g.root);
    assert_eq!(w.app.state.repo.current().branch, "main");
    let path = tmp.0.join("TapTap-feature-ui");
    let tree = w.app.state.repo.branch_worktree("feature/ui").unwrap();
    assert_eq!(tree.path, path);
    assert_eq!(
        Git::new(path.clone()).status().unwrap().upstream,
        "team/feature/ui"
    );
    branch_menu(&mut w, "feature/ui");
    w.click_control(Role::MenuItem, "打开所在工作树");
    assert_eq!(w.app.state.repo.root, path);
}

#[test]
fn remote_menu_checkout_delete_cancel_and_refresh() {
    let (_tmp, g, bare, mut w) = remote_window();
    branch_menu(&mut w, "team/feature/ui");
    w.click_control(Role::MenuItem, "检出 team/feature/ui...");
    let status = g.status().unwrap();
    assert_eq!(status.head.branch, "feature/ui");
    assert_eq!(status.upstream, "team/feature/ui");
    branch_menu(&mut w, "team/feature/ui");
    w.click_control(Role::MenuItem, "删除 team/feature/ui");
    w.settle();
    assert!(
        has_text(&w, git::short(&status.head.oid))
            || has_text(&w, &format!("预期提交  {}", git::short(&status.head.oid)))
    );
    w.click_control(Role::Button, "取消");
    w.settle();
    let key = "refs/heads/feature/ui";
    assert_eq!(bare.text(&["rev-parse", key]).unwrap(), status.head.oid);
    branch_menu(&mut w, "team/feature/ui");
    w.click_control(Role::MenuItem, "删除 team/feature/ui");
    w.settle();
    w.click_control(Role::Button, "确认删除");
    assert!(bare.text(&["rev-parse", "--verify", key]).is_err());
    assert_eq!(g.status().unwrap().head, status.head);
    assert!(
        !w.app
            .state
            .repo
            .refs
            .iter()
            .any(|r| r.key == "refs/remotes/team/feature/ui")
    );
}

#[test]
fn remote_menu_comparison_is_read_only_and_switches_files() {
    let (_tmp, g, _, mut w) = remote_window();
    let pending = g.root.join("pending");
    fs::write(&pending, "index").unwrap();
    g.read(&["add", "pending"]).unwrap();
    fs::write(&pending, "work").unwrap();
    w.app.state.refresh();
    w.wait();
    let before = g.status().unwrap();
    branch_menu(&mut w, "team/feature/ui");
    w.click_control(Role::MenuItem, "与当前对比");
    w.screenshot("remote-comparison");
    assert!(has_text(&w, "remote a.txt") && has_text(&w, "+1"));
    assert!(!has_text(&w, "remote b.txt"));
    w.click_control(Role::Label, "b.txt");
    assert!(has_text(&w, "remote b.txt") && !has_text(&w, "remote a.txt"));
    w.click_control(Role::Button, "关闭");
    w.settle();
    branch_menu(&mut w, "origin/main");
    w.click_control(Role::MenuItem, "与当前对比");
    assert!(has_text(&w, "两个提交之间没有文件差异。"));
    w.escape();
    let after = g.status().unwrap();
    assert_eq!(before.head, after.head);
    assert_eq!(before.index, after.index);
    assert_eq!(fs::read_to_string(&pending).unwrap(), "work");
    assert!(!g.root.join("a.txt").exists());
    g.read(&["update-ref", "refs/remotes/team/feature/ui", "HEAD"])
        .unwrap();
    branch_menu(&mut w, "team/feature/ui");
    w.click_control(Role::MenuItem, "与当前对比");
    assert!(has_text(&w, "远程跟踪分支已变化，请刷新后重试。"));
    assert!(!has_text(&w, "remote a.txt"));
}

#[test]
fn remote_menu_comparison_without_head_and_github_availability() {
    let (_tmp, g) = fixture();
    let (_server_tmp, server) = fixture();
    server
        .read(&["commit", "--allow-empty", "-qm", "base"])
        .unwrap();
    g.read(&["remote", "add", "team", server.root.to_str().unwrap()])
        .unwrap();
    g.read(&["fetch", "team"]).unwrap();
    g.read(&[
        "remote",
        "set-url",
        "team",
        "https://github.com/example/project.git",
    ])
    .unwrap();
    let mut w = open(&g, 960., 620.);
    branch_menu(&mut w, "team/main");
    assert!(
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("创建拉取请求...") && !n.is_disabled())
    );
    w.click_control(Role::MenuItem, "与当前对比");
    assert!(has_text(&w, "当前 HEAD 尚无提交，无法对比。"));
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
            .skip(TOOLBAR_TOP as usize + 1)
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
        n.y0 > TOOLBAR_TOP as f64 && n.y0 < TOOLBAR_TOP as f64 + 31. && n.x0 > 94. && n.x0 < 159.,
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
    #[cfg(not(target_os = "macos"))]
    let (git_exe, bash) = {
        let install = tmp.0.join("Git for Windows");
        let bash = install.join("git-bash.exe");
        fs::create_dir_all(install.join("cmd")).unwrap();
        fs::write(&bash, []).unwrap();
        let git_exe = install.join("cmd/git.exe");
        fs::write(&git_exe, []).unwrap();
        (git_exe, bash)
    };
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
        #[cfg(not(target_os = "macos"))]
        {
            Arc::make_mut(&mut active.settings).git_path = git_exe.to_str().unwrap().to_owned();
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
        }
        #[cfg(target_os = "macos")]
        {
            Arc::make_mut(&mut active.settings).terminal =
                smallgit::settings::Terminal::MacTerminal;
            let cmd = external::terminal(&active).unwrap();
            assert_eq!(cmd.get_program(), "/usr/bin/open");
            assert_eq!(
                cmd.get_args().collect::<Vec<_>>(),
                ["-a", "Terminal", expected.to_str().unwrap()]
            );
        }
        w.click(230., TAB_Y);
    }
}
