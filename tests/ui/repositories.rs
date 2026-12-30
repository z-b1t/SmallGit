use super::*;

#[test]
fn submodule_sidebar() {
    let (_tmp, g) = fixture();
    let (_source, source) = fixture();
    source
        .read(&["commit", "--allow-empty", "-qm", "init"])
        .unwrap();
    let path = "assets/bundles/respack/config";
    let sibling = "assets/bundles/scripts";
    for module in [sibling, path] {
        g.read(&[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--",
            source.root.to_str().unwrap(),
            module,
        ])
        .unwrap();
    }
    g.read(&["commit", "-qm", "add submodules"]).unwrap();
    g.read(&["submodule", "deinit", "--", sibling]).unwrap();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1240., 780., 1.).unwrap(),
    };
    w.wait();
    let tree = w.ctx.accessibility();
    let rows = tree
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::TreeItem)
        .map(|(_, node)| (node.level().unwrap(), node.label().unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        [
            (0, "assets"),
            (1, "bundles"),
            (2, "respack"),
            (3, "config"),
            (2, "scripts")
        ]
    );
    let child = Git::new(g.root.join(path));
    fs::write(child.root.join("data"), "staged").unwrap();
    child.read(&["add", "data"]).unwrap();
    fs::write(child.root.join("data"), "edited").unwrap();
    fs::write(child.root.join("new"), "untracked").unwrap();
    w.app.state.refresh();
    w.wait();
    assert!(w.app.state.repo.status.clean());
    w.control_rect(Role::TreeItem, "●2  config", 0);

    source
        .read(&["commit", "--allow-empty", "-qm", "upstream"])
        .unwrap();
    child.read(&["fetch", "origin"]).unwrap();
    w.app.state.refresh();
    w.wait();
    w.control_rect(Role::TreeItem, "●2  ↓1  config", 0);
    w.screenshot("submodule-status");

    child.read(&["merge", "--ff-only", "origin/main"]).unwrap();
    w.app.state.refresh();
    w.wait();
    w.control_rect(Role::TreeItem, "●2  config", 0);
    let work = &w.app.state.repo.status.work;
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].path, path);
    let diff = g.patch(&Source::Work, &work[0]).unwrap();
    assert_eq!((diff.adds, diff.dels), (1, 1));
    assert!(!diff.lines.iter().any(|line| line.text.contains("-dirty")));
    g.read(&["add", path]).unwrap();
    let status = g.status().unwrap();
    assert!(status.work.is_empty());
    assert_eq!(status.staged.len(), 1);
    g.read(&["commit", "-qm", "follow upstream"]).unwrap();
    child.read(&["add", "."]).unwrap();
    child
        .read(&[
            "-c",
            "user.name=Tester",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "local changes",
        ])
        .unwrap();
    w.app.state.refresh();
    w.wait();
    w.control_rect(Role::TreeItem, "config", 0);
    assert_eq!(w.app.state.repo.status.work.len(), 1);
    assert_eq!(w.app.state.repo.status.work[0].path, path);
    w.screenshot("submodule-version");
    g.read(&["add", path]).unwrap();
    g.read(&["commit", "-qm", "update submodule"]).unwrap();
    w.app.state.refresh();
    w.wait();
    w.click_control(Role::Label, "子模块");
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.role() == Role::TreeItem)
    );
    w.click_control(Role::Label, "子模块");
    w.settle();
    let menu = |w: &mut WindowTest| {
        let r = w.control_rect(Role::TreeItem, "config", 0);
        w.context((r.x1 - 28.) as f32, ((r.y0 + r.y1) * 0.5) as f32);
    };
    menu(&mut w);
    w.screenshot("submodule-menu");
    w.click_control(Role::MenuItem, "删除 config…");
    w.click_control(Role::Button, "取消");
    assert!(g.root.join(path).is_dir());
    menu(&mut w);
    w.click_control(Role::MenuItem, "更改源 URL…");
    assert_eq!(
        w.app.state.forms.submodule_url,
        w.app.state.repo.submodules[0].url
    );
    w.ctx.input.keys.push(Key::SelectAll);
    w.frame();
    let url = "https://example.invalid/config.git";
    w.ctx.input.text.push_str(url);
    w.frame();
    w.click_control(Role::Button, "保存");
    assert_eq!(w.app.state.repo.submodules[0].url, url);
    g.read(&["add", ".gitmodules"]).unwrap();
    menu(&mut w);
    w.click_control(Role::MenuItem, "打开 config");
    assert_eq!(
        w.app.state.repo.root.canonicalize().unwrap(),
        g.root.join(path).canonicalize().unwrap()
    );
    assert!(w.app.state.repo.submodules.is_empty());
    w.click(230., 45.);
    w.click_control(Role::TreeItem, "config");
    w.click_control(Role::TreeItem, "config");
    assert_eq!(w.app.state.repo.name(), "config");
    w.click(230., 45.);
    menu(&mut w);
    w.click_control(Role::MenuItem, "删除 config…");
    w.click_control(Role::Button, "确认删除");
    assert_eq!(w.app.state.repo.submodules.len(), 1);
    assert_eq!(w.app.state.repo.submodules[0].path, sibling);
    assert!(!g.root.join(path).exists());
}

#[test]
fn remove_added_files_from_both_menus() {
    let (_tmp, g) = fixture();
    fs::write(g.root.join("staged.txt"), "staged").unwrap();
    g.read(&["add", "--", "staged.txt"]).unwrap();
    fs::write(g.root.join("untracked.txt"), "new").unwrap();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860., 1.).unwrap(),
    };
    w.wait();
    for name in ["untracked.txt", "staged.txt"] {
        let file = w.control_rect(Role::Label, name, 0);
        w.context(file.x0 as f32 + 10., ((file.y0 + file.y1) * 0.5) as f32);
        w.click_control(Role::MenuItem, "移除（Remove）…");
        assert!(g.root.join(name).exists());
        w.click_control(Role::Button, "确认移除");
        w.wait();
        assert!(!g.root.join(name).exists());
    }
    assert!(!g.status().unwrap().has_changes());
}

#[test]
fn tabs_and_context_actions() {
    let (tmp, g) = fixture();
    prepare(&g);
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860., 1.).unwrap(),
    };
    w.wait();
    w.app.state.draft = "尚未提交的说明".into();
    w.app.state.request(Job::Clone(
        g.root.display().to_string(),
        tmp.0.join("测试副本"),
    ));
    w.wait();
    assert_eq!(w.app.state.repo.name(), "测试副本");
    assert!(w.app.state.draft.is_empty());
    w.click(230., 45.);
    assert_eq!(w.app.state.repo.name(), "TapTap");
    assert_eq!(w.app.state.draft, "尚未提交的说明");
    w.settle();
    w.screenshot("tabs");
    w.app.state.open_path(g.root.join("Assets"));
    w.wait();
    assert_eq!(w.app.state.draft, "尚未提交的说明");
    let file = w.control_rect(Role::Label, "Assets/Scripts/Game/PlayerInventory.cs", 0);
    w.context(file.x0 as f32 + 10., ((file.y0 + file.y1) * 0.5) as f32);
    w.screenshot("file-menu");
    w.click_control(Role::MenuItem, "丢弃未暂存修改…");
    assert_eq!(
        w.app.state.forms.discard.as_ref().unwrap().file.path,
        "Assets/Scripts/Game/PlayerInventory.cs"
    );
    w.escape();
    let branch = w.control_rect(Role::Label, "feature/inventory", 0);
    w.context(90., (branch.y0 + 5.) as f32);
    w.screenshot("branch-menu");
    w.click_control(Role::MenuItem, "合并到当前分支…");
    w.settle();
    w.screenshot("merge");
    assert_eq!(w.app.state.forms.merge, "refs/heads/feature/inventory");
    w.escape();
    w.context(410., 250.);
    w.screenshot("commit-menu");
    w.click(490., 290.);
    assert_eq!(
        w.app.state.forms.branch_base.as_deref(),
        Some(w.app.state.repo.log[1].oid.as_str())
    );
    w.escape();
    w.app.state.forms.discard = None;
    w.click_control(Role::Label, "丢弃");
    w.settle();
    w.screenshot("discard");
    assert!(
        !w.app
            .state
            .forms
            .batch
            .as_ref()
            .unwrap()
            .selected
            .is_empty()
    );
    w.escape();
    assert_eq!(g.status().unwrap().work.len(), 3);
    w.click_control(Role::Label, "贮藏");
    w.settle();
    w.screenshot("stash");
    w.click_control(Role::CheckBox, "未跟踪的文件");
    w.click_control(Role::Button, "确定");
    assert!(w.app.state.repo.status.clean());
    assert!(w.app.state.open[3]);
    let stash = w.app.state.repo.refs.iter().find(|r| r.group == 3).unwrap();
    let entry = w.control_rect(Role::Label, &stash.name, 0);
    w.context(83., (entry.y0 + 5.) as f32);
    w.screenshot("stash-menu");
    w.click_control(Role::MenuItem, "恢复这条贮藏…");
    w.settle();
    w.screenshot("apply");
    assert!(!w.app.state.forms.stash_oid.is_empty());
    w.click_control(Role::CheckBox, "同时恢复原来的暂存状态");
    w.click_control(Role::Button, "恢复");
    assert_eq!(g.status().unwrap().staged.len(), 1);
    assert_eq!(g.status().unwrap().work.len(), 3);
    assert!(w.app.state.repo.refs.iter().any(|r| r.group == 3));
    w.click(1290., 88.);
    w.settle();
    w.screenshot("clone");
    w.escape();
    w.click(440., 46.);
    assert_eq!(w.app.state.repo.name(), "测试副本");
    w.click(533., 46.);
    assert_eq!(w.app.state.repo.name(), "TapTap");
    w.click(330., 46.);
    w.escape();
    assert_eq!(w.app.state.draft, "尚未提交的说明");
    w.app.state.draft.clear();
    w.click(330., 46.);
    assert!(!w.app.state.ready());
}

#[test]
fn clone_form_opens_the_new_checkout() {
    let (tmp, g) = fixture();
    fs::write(g.root.join("说明文件"), "demo").unwrap();
    g.read(&["add", "--", "说明文件"]).unwrap();
    g.read(&["commit", "-qm", "初始"]).unwrap();
    let parent = tmp.0.join("保存到");
    fs::create_dir(&parent).unwrap();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860., 1.).unwrap(),
    };
    w.wait();
    w.click(1290., 88.);
    w.settle();
    w.click(550., 355.);
    w.ctx.input.text.push_str(g.root.to_str().unwrap());
    w.frame();
    w.click(550., 455.);
    w.ctx.input.text.push_str(parent.to_str().unwrap());
    w.frame();
    w.settle();
    w.screenshot("clone-filled");
    w.click_control(Role::Button, "克隆并打开");
    let path = parent.join("TapTap");
    assert_eq!(
        w.app.state.repo.root.canonicalize().unwrap(),
        path.canonicalize().unwrap()
    );
    assert_eq!(fs::read_to_string(path.join("说明文件")).unwrap(), "demo");
}

#[test]
fn double_click_interrupts_history_preview() {
    let (_tmp, g) = fixture();
    fs::write(g.root.join("base"), "base").unwrap();
    g.read(&["add", "base"]).unwrap();
    g.read(&["commit", "-qm", "base"]).unwrap();
    g.read(&["branch", "feature"]).unwrap();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860., 1.).unwrap(),
    };
    w.wait();
    let branch = w.control_rect(Role::Label, "feature", 0);
    w.ctx.input.pointer = Some((85., (branch.y0 + 5.) as f32));
    for _ in 0..2 {
        w.ctx.input.pressed = true;
        w.frame();
        w.ctx.input.released = true;
        w.frame();
    }
    w.wait();
    assert_eq!(g.status().unwrap().head.branch, "feature");
    assert_eq!(w.app.state.repo.current().branch, "feature");
    w.click_control(Role::Label, "main");
    assert_eq!(w.app.state.repo.target().unwrap().name, "main");
    assert_eq!(g.status().unwrap().head.branch, "feature");
    w.screenshot("branch-preview");
    w.click_control(Role::Button, "清除历史筛选");
    assert!(w.app.state.repo.target().is_none());
    assert_eq!(w.app.state.repo.current().branch, "feature");
}

#[test]
fn add_tab_does_not_lose_picker_result_on_refocus() {
    let (_tmp, g) = fixture();
    let (_other_tmp, other) = fixture();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860., 1.).unwrap(),
    };
    w.wait();
    w.app.state.draft = "草稿".into();
    let key = w.press_open();
    w.ctx.set_window_focused(false);
    w.frame();
    w.ctx.set_window_focused(true);
    w.frame();
    w.ctx.input.file_dialog = Some((key, vec![other.root.clone()]));
    w.wait();
    assert_eq!(
        w.app.state.repo.root.canonicalize().unwrap(),
        other.root.canonicalize().unwrap()
    );
    assert!(w.app.state.draft.is_empty());
    w.click(231., 47.);
    assert_eq!(w.app.state.draft, "草稿");
}

#[test]
fn add_tab_handles_cancel_unavailable_and_busy_refresh() {
    let (_first, g) = fixture();
    let (_second, other) = fixture();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860., 1.).unwrap(),
    };
    w.wait();
    let key = w.press_open();
    w.ctx.input.file_dialog = Some((key, Vec::new()));
    w.wait();
    assert!(!w.app.state.picking_folder);
    assert_eq!(
        w.app.state.repo.root.canonicalize().unwrap(),
        g.root.canonicalize().unwrap()
    );

    let key = w.press_open();
    w.app.state.refresh();
    w.frame();
    assert!(w.app.state.locked());
    w.ctx.input.file_dialog = Some((key, vec![other.root.clone()]));
    w.wait();
    assert_eq!(
        w.app.state.repo.root.canonicalize().unwrap(),
        other.root.canonicalize().unwrap()
    );

    w.ctx.input.shortcuts.push(Shortcut::command('o'));
    let request = w.ctx.frame(&mut w.screen, &mut w.app).file_dialog.unwrap();
    w.ctx.input.file_dialog_unavailable = Some(request.0);
    w.frame();
    w.settle();
    w.ctx.input.text.push_str(g.root.to_str().unwrap());
    w.frame();
    w.click_control(Role::Button, "打开仓库");
    assert_eq!(
        w.app.state.repo.root.canonicalize().unwrap(),
        g.root.canonicalize().unwrap()
    );
}
