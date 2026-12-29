use super::*;

fn window(dir: &std::path::Path, root: Option<PathBuf>) -> WindowTest {
    let app = Desktop::with_library(root, library::Library::load(Some(dir.join("recent.txt"))));
    let mut w = WindowTest {
        ctx: Context::new(Theme {
            motion: 0.,
            ..colors::theme(app.state.settings.dark)
        }),
        app,
        screen: Offscreen::with_fonts(960., 620., 1., &fonts()).unwrap(),
    };
    w.wait();
    w
}

fn open_panel(w: &mut WindowTest) {
    w.ctx.input.shortcuts.push(Shortcut::command(','));
    w.wait();
    w.settle();
}

#[test]
fn theme_defaults_to_light_and_applies_across_restarts() {
    let (tmp, g) = fixture();
    prepare(&g);
    let mut w = window(&tmp.0, Some(g.root.clone()));
    assert_eq!(w.ctx.theme().background, Color::hex(0xffffff));
    open_panel(&mut w);
    w.click_control(Role::Link, "外观");
    w.click_control(Role::RadioButton, "深色");
    w.click_control(Role::Button, "应用");
    w.settle();
    w.screenshot("settings-appearance");
    assert!(w.app.state.settings.dark);
    assert_eq!(w.ctx.theme().background, colors::DARK.background);
    w.click_control(Role::RadioButton, "浅色");
    w.click_control(Role::Button, "取消");
    w.settle();
    assert!(w.ctx.theme().is_dark());
    let mut w = window(&tmp.0, Some(g.root.clone()));
    assert!(w.ctx.theme().is_dark());
    w.screenshot("workspace-dark");
    open_panel(&mut w);
    w.click_control(Role::Link, "外观");
    w.click_control(Role::RadioButton, "浅色");
    w.click_control(Role::Button, "确定");
    w.settle();
    assert_eq!(w.ctx.theme().background, Color::hex(0xffffff));
    assert!(!Settings::load(&tmp.0.join("settings.toml")).unwrap().dark);
}

#[test]
fn preferences_on_home_and_in_repo_apply_cancel_and_restart() {
    let (tmp, g) = fixture();
    let mut w = window(&tmp.0, None);
    #[cfg(not(target_os = "macos"))]
    w.click_control(Role::Label, "设置");
    #[cfg(target_os = "macos")]
    w.app
        .menu
        .pending
        .borrow_mut()
        .push_back(macos::Command::Settings);
    w.settle();
    w.screenshot("settings-git");
    w.click_control(Role::Link, "差异显示");
    w.click_control(Role::Switch, "显示行号");
    w.click_control(Role::Button, "取消");
    w.settle();
    assert!(w.app.state.settings.line_numbers);
    assert!(!tmp.0.join("settings.toml").exists());
    w.app.state.open_path(g.root.clone());
    w.wait();
    open_panel(&mut w);
    w.click_control(Role::Link, "提交身份");
    w.settle();
    if g.identity(false)
        .is_ok_and(|identity| identity == git::Identity::default())
    {
        w.screenshot("settings-identity");
    }
    w.click_control(Role::Link, "提交模板");
    w.click_control(Role::MultilineTextInput, "输入提交说明模板");
    w.ctx.input.text.push_str("提交说明");
    w.wait();
    w.screenshot("settings-template");
    w.click_control(Role::Link, "外部工具");
    w.settle();
    w.screenshot("settings-tools");
    w.click_control(Role::Link, "差异显示");
    w.settle();
    w.screenshot("settings-diff");
    w.click_control(Role::Switch, "显示行号");
    w.click_control(Role::Switch, "显示空白字符");
    w.click_control(Role::Switch, "忽略空白字符变化");
    w.settle();
    w.screenshot("settings-diff-changed");
    w.click_control(Role::Link, "刷新与性能");
    w.settle();
    w.screenshot("settings-performance");
    w.click_control(Role::Switch, "窗口重新获得焦点时刷新仓库");
    w.click_control(Role::Switch, "启动后预加载其他仓库");
    w.click_control(Role::Button, "应用");
    assert!(!w.app.state.settings.refresh_focus);
    assert_eq!(w.app.state.draft, "提交说明");
    assert!(
        w.app.state.editor.hide_numbers,
        "{:?}",
        w.app.state.settings
    );
    w.click_control(Role::Button, "恢复默认设置");
    w.click_control(Role::Button, "取消");
    w.settle();
    let mut w = window(&tmp.0, Some(g.root.clone()));
    let v = &w.app.state.settings;
    assert_eq!(v.template, "提交说明");
    assert!(v.ignore_space && !v.line_numbers && !v.preload && !v.refresh_focus);
    assert!(!v.show_spaces && w.app.state.editor.hide_spaces);
    assert!(w.app.state.editor.hide_numbers);
    assert!(
        !fs::read_to_string(tmp.0.join("settings.toml"))
            .unwrap()
            .contains("ui@example.invalid")
    );
    open_panel(&mut w);
    w.click_control(Role::Button, "恢复默认设置");
    w.click_control(Role::Button, "确定");
    w.settle();
    assert_eq!(*w.app.state.settings, Settings::default());
    assert_eq!(g.identity(true).unwrap().name, "示例用户 A");
}

#[test]
fn settings_navigation_and_actions_stay_in_place_on_resize_and_scroll() {
    use smallgit::settings::{Compare, Editor, Terminal};
    let (tmp, g) = fixture();
    let exe = tmp
        .0
        .join("Tools")
        .join("Example.exe")
        .display()
        .to_string();
    let settings = Settings {
        editor: Editor::Custom,
        editor_path: exe.clone(),
        terminal: Terminal::Custom,
        terminal_path: exe.clone(),
        compare: Compare::Custom,
        compare_path: exe,
        ..Settings::default()
    };
    fs::write(
        tmp.0.join("settings.toml"),
        toml::to_string(&settings).unwrap(),
    )
    .unwrap();
    let mut w = window(&tmp.0, Some(g.root.clone()));
    open_panel(&mut w);
    for (width, height, scale) in [(1390., 890., 1.), (960., 650., 1.25)] {
        w.screen = Offscreen::new(width, height, scale).unwrap();
        w.wait();
        let footer = w.control_rect(Role::Button, "确定", 0);
        let nav = w.control_rect(Role::Link, "外部工具", 0);
        assert!(
            footer.y1 < f64::from(height) && footer.y1 > f64::from(height - 50.),
            "{footer:?}"
        );
        for label in [
            "Git 与分支",
            "提交身份",
            "提交模板",
            "差异显示",
            "刷新与性能",
            "外部工具",
        ] {
            w.click_control(Role::Link, label);
            assert_eq!(footer, w.control_rect(Role::Button, "确定", 0));
            assert_eq!(nav, w.control_rect(Role::Link, "外部工具", 0));
        }
        if width > 1000. {
            w.screenshot("settings-wide");
        } else {
            w.ctx.input.pointer = Some((570., 300.));
            w.ctx.input.scroll = 800.;
            w.frame();
            w.settle();
            w.screenshot("settings-scaled");
            let field = w.control_rect(Role::MultilineTextInput, "冲突解决工具参数", 0);
            assert!(field.y1 < footer.y0 && field.height() > 80.);
            assert_eq!(footer, w.control_rect(Role::Button, "确定", 0));
            assert_eq!(nav, w.control_rect(Role::Link, "外部工具", 0));
        }
    }
}

#[test]
fn template_and_cache_changes_preserve_drafts_and_reset_after_commit() {
    let (tmp, g) = fixture();
    fs::write(g.root.join("file"), "new\n").unwrap();
    g.read(&["add", "."]).unwrap();
    let v = Settings {
        template: "类型\n\n说明".into(),
        page: 100,
        cached_tabs: 0,
        ..Default::default()
    };
    fs::write(tmp.0.join("settings.toml"), toml::to_string(&v).unwrap()).unwrap();
    let mut w = window(&tmp.0, Some(g.root.clone()));
    assert_eq!(w.app.state.draft, v.template);
    assert_eq!(w.app.state.repo.scope.count, 100);
    w.app.state.draft = "实际草稿".into();
    let other = tmp.0.join("other");
    g.read(&["init", "-q", "-b", "main", other.to_str().unwrap()])
        .unwrap();
    w.app.state.open_path(other);
    w.wait();
    assert_eq!(w.app.state.draft, v.template);
    let next = Arc::new(Settings {
        template: "新模板".into(),
        page: 500,
        ..v
    });
    w.app.tabs.apply_settings(&mut w.app.state, next, false);
    w.wait();
    assert_eq!(w.app.state.draft, "新模板");
    w.click_control(Role::Label, "TapTap");
    assert_eq!(w.app.state.draft, "实际草稿");
    assert_eq!(w.app.state.repo.scope.count, 500);
    w.ctx.input.shortcuts.push(Shortcut::command('1'));
    w.wait();
    w.click_control(Role::Button, "提交");
    assert_eq!(w.app.state.draft, "新模板");
    assert_eq!(g.text(&["log", "-1", "--format=%s"]).unwrap(), "实际草稿");
}

#[test]
fn repository_badge_updates_in_background_without_pulling() {
    let (tmp, g) = fixture();
    let (_remote_tmp, remote) = fixture();
    remote
        .read(&["commit", "--allow-empty", "-qm", "first"])
        .unwrap();
    g.read(&["remote", "add", "origin", remote.root.to_str().unwrap()])
        .unwrap();
    g.read(&["fetch", "origin"]).unwrap();
    g.read(&["switch", "-C", "main", "origin/main"]).unwrap();
    let head = g.status().unwrap().head;
    let foreground = tmp.0.join("foreground");
    g.read(&["init", "-q", "-b", "main", foreground.to_str().unwrap()])
        .unwrap();
    fs::write(
        tmp.0.join("tabs.txt"),
        format!("0\n{}\n{}", foreground.display(), g.root.display()),
    )
    .unwrap();
    let settings = Settings {
        fetch_minutes: 5,
        preload: false,
        ..Default::default()
    };
    fs::write(
        tmp.0.join("settings.toml"),
        toml::to_string(&settings).unwrap(),
    )
    .unwrap();
    remote
        .read(&["commit", "--allow-empty", "-qm", "second"])
        .unwrap();
    g.read(&["fetch", "origin"]).unwrap();
    let mut w = window(&tmp.0, None);
    let wait_for = |w: &mut WindowTest, count: usize| {
        let start = Instant::now();
        while w.app.tabs.other[0].repo.status.behind != count {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(15));
            w.frame();
        }
        w.frame();
        w.control_rect(Role::Label, &format!("可拉取 {count} 个提交"), 0);
    };
    wait_for(&mut w, 1);
    remote
        .read(&["commit", "--allow-empty", "-qm", "third"])
        .unwrap();
    w.app.tabs.other[0].next_fetch = Some(Duration::ZERO);
    wait_for(&mut w, 2);
    assert_eq!(w.app.state.repo.name(), "foreground");
    assert_eq!(g.status().unwrap().head, head);
    w.screenshot("tab-behind");
    w.click_control(Role::Label, "TapTap");
    assert_eq!(w.app.state.repo.status.behind, 2);
    g.read(&["merge", "--ff-only", "origin/main"]).unwrap();
    w.app.state.refresh();
    w.wait();
    assert_eq!(w.app.state.repo.status.behind, 0);
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("可拉取 2 个提交"))
    );
}

#[test]
fn scheduled_fetch_updates_tracking_ref_only() {
    let (tmp, g) = fixture();
    let remote = tmp.0.join("remote");
    g.read(&["init", "-q", "-b", "main", remote.to_str().unwrap()])
        .unwrap();
    g.read(&["remote", "add", "origin", remote.to_str().unwrap()])
        .unwrap();
    let other = Git::new(remote);
    other
        .read(&[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "sample",
        ])
        .unwrap();
    let v = Settings {
        fetch_minutes: 5,
        ..Default::default()
    };
    fs::write(tmp.0.join("settings.toml"), toml::to_string(&v).unwrap()).unwrap();
    let mut w = window(&tmp.0, Some(g.root.clone()));
    assert!(!w.app.state.repo.refs.iter().any(|r| r.group == 2));
    w.app.state.next_fetch = Some(Duration::ZERO);
    let started = Instant::now();
    while !w
        .app
        .state
        .repo
        .refs
        .iter()
        .any(|r| r.key == "refs/remotes/origin/main")
    {
        assert!(started.elapsed() < Duration::from_secs(12));
        w.frame();
        std::thread::sleep(Duration::from_millis(20));
    }
    w.wait();
    assert!(g.status().unwrap().head.oid.is_empty());
    assert!(!g.root.join(".git/FETCH_HEAD").exists());
}

#[test]
fn external_comparison_uses_selected_versions_and_conflicts_pass_separate_arguments() {
    let (_tmp, mut g) = fixture();
    let path = "目录 空格 & {local}.txt";
    let commit = |g: &Git, text: &str| {
        fs::write(g.root.join(path), text).unwrap();
        g.read(&["add", "--", path]).unwrap();
        g.read(&["commit", "-qm", text]).unwrap();
    };
    commit(&g, "base");
    let first = g.status().unwrap().head.oid;
    g.read(&["switch", "-c", "feature"]).unwrap();
    commit(&g, "theirs");
    g.read(&["switch", "main"]).unwrap();
    commit(&g, "ours");
    fs::write(g.root.join(path), "staged").unwrap();
    g.read(&["add", "--", path]).unwrap();
    fs::write(g.root.join(path), "work").unwrap();
    let status = g.status().unwrap();
    let history = Source::History {
        oid: status.head.oid,
        parent: Some(first),
    };
    for (source, file, expected) in [
        (Source::Work, &status.work[0], ["staged", "work"]),
        (Source::Index, &status.staged[0], ["ours", "staged"]),
        (history, &status.staged[0], ["base", "ours"]),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let pair = external::pair(&g, &source, file, &dir).unwrap();
        assert_eq!(pair.map(|p| fs::read_to_string(p).unwrap()), expected);
    }
    assert_eq!(fs::read_to_string(g.root.join(path)).unwrap(), "work");
    g.read(&[
        "restore",
        "--source=HEAD",
        "--staged",
        "--worktree",
        "--",
        path,
    ])
    .unwrap();
    assert!(g.read(&["merge", "--no-edit", "feature"]).is_err());
    let conflict = g.status().unwrap();
    let v = Arc::make_mut(&mut g.settings);
    v.conflict_path = "test.exe".into();
    v.conflict_args = "--wait\n{base}\n{local}\n{remote}\n--output={merged}".into();
    let dir = tempfile::tempdir().unwrap();
    let command = external::conflict(&g, &conflict, path, &dir).unwrap();
    let args: Vec<_> = command.get_args().collect();
    assert_eq!(args.len(), 5);
    assert_eq!(args[0], "--wait");
    for (p, expected) in args[1..4].iter().zip(["base", "ours", "theirs"]) {
        assert_eq!(fs::read_to_string(p).unwrap(), expected);
    }
    assert_eq!(
        args[4].to_str().unwrap(),
        format!("--output={}", g.root.join(path).display())
    );
    assert_eq!(g.status().unwrap().conflicts, 1);
    let config = Arc::make_mut(&mut g.settings);
    config.terminal = smallgit::settings::Terminal::Custom;
    config.terminal_path = "My Terminal.exe".into();
    assert_eq!(
        external::terminal(&g).unwrap().get_program(),
        "My Terminal.exe"
    );
}

#[test]
fn compare_rejects_oversized_versions_before_writing_snapshots() {
    let (_tmp, g) = fixture();
    let name = "file.dat";
    fs::File::create(g.root.join(name))
        .unwrap()
        .set_len(git::EXTERNAL_BYTES + 1)
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let check = |file: &File| {
        let err = external::pair(&g, &Source::Work, file, &dir).unwrap_err();
        assert!(err.contains("48 MiB"), "{err}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    };
    check(&g.status().unwrap().work[0]);
    g.read(&["add", "--", name]).unwrap();
    fs::write(g.root.join(name), "small").unwrap();
    check(&g.status().unwrap().work[0]);
    assert_eq!(fs::read(g.root.join(name)).unwrap(), b"small");
}

#[test]
fn comparison_streams_exact_binary_bodies_and_empty_sides() {
    let (_tmp, g) = fixture();
    let name = "文件 [x].bin";
    let path = g.root.join(name);
    let base = [0, 1, 10, 13, 0, 255];
    fs::write(&path, base).unwrap();
    g.read(&["add", "--", name]).unwrap();
    let check = |src: &Source, f: &File, left: &[u8], right: &[u8]| {
        let temp = tempfile::tempdir().unwrap();
        let [a, b] = external::pair(&g, src, f, &temp).unwrap();
        assert_eq!(fs::read(&a).unwrap(), left);
        assert_eq!(fs::read(&b).unwrap(), right);
    };
    check(&Source::Index, &g.status().unwrap().staged[0], &[], &base);
    g.read(&["commit", "-qm", "binary"]).unwrap();
    let staged = [0, 255, 10, 10, 0, 13, 10];
    fs::write(&path, staged).unwrap();
    g.read(&["add", "--", name]).unwrap();
    check(
        &Source::Index,
        &g.status().unwrap().staged[0],
        &base,
        &staged,
    );
    let work = [b'a', 0, b'\n', 255].repeat(350_000);
    fs::write(&path, &work).unwrap();
    check(&Source::Work, &g.status().unwrap().work[0], &staged, &work);
    fs::remove_file(&path).unwrap();
    check(&Source::Work, &g.status().unwrap().work[0], &staged, &[]);
    fs::File::create(&path)
        .unwrap()
        .set_len(git::EXTERNAL_BYTES + 1)
        .unwrap();
    g.read(&["add", "--", name]).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let err =
        external::pair(&g, &Source::Index, &g.status().unwrap().staged[0], &temp).unwrap_err();
    assert!(err.contains("48 MiB"));
    assert_eq!(temp.path().read_dir().unwrap().count(), 0);
}
