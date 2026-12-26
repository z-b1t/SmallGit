use super::*;

#[test]
fn tabs_and_context_actions() {
    let (tmp, g) = fixture();
    prepare(&g);
    let caption = TITLE_HEIGHT as f32;
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860. + caption, 1.).unwrap(),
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
    w.click(50., 45. + caption);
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
    w.context(90., 280. + caption);
    w.screenshot("branch-menu");
    w.click(164., 344. + caption);
    w.settle();
    w.screenshot("merge");
    assert_eq!(w.app.state.forms.merge, "refs/heads/feature/inventory");
    w.escape();
    w.context(410., 250. + caption);
    w.screenshot("commit-menu");
    w.click(490., 290. + caption);
    assert_eq!(
        w.app.state.forms.branch_base.as_deref(),
        Some(w.app.state.repo.log[1].oid.as_str())
    );
    w.escape();
    w.app.state.forms.discard = None;
    w.click(536., 88. + caption);
    w.settle();
    w.screenshot("discard");
    assert!(w.app.state.forms.discard.is_some());
    w.escape();
    assert_eq!(g.status().unwrap().work.len(), 3);
    w.click(470., 88. + caption);
    w.settle();
    w.screenshot("stash");
    w.click_control(Role::CheckBox, "包含未跟踪文件（1）");
    w.click_control(Role::Button, "贮藏");
    assert!(w.app.state.repo.status.clean());
    assert!(w.app.state.open[3]);
    w.context(83., 483. + caption);
    w.screenshot("stash-menu");
    w.click(140., 523. + caption);
    w.settle();
    w.screenshot("apply");
    assert!(!w.app.state.forms.stash_oid.is_empty());
    w.click_control(Role::CheckBox, "同时恢复原来的暂存状态");
    w.click_control(Role::Button, "恢复");
    assert_eq!(g.status().unwrap().staged.len(), 1);
    assert_eq!(g.status().unwrap().work.len(), 3);
    assert!(w.app.state.repo.refs.iter().any(|r| r.group == 3));
    w.click(1290., 88. + caption);
    w.settle();
    w.screenshot("clone");
    w.escape();
    w.click(260., 46. + caption);
    assert_eq!(w.app.state.repo.name(), "测试副本");
    w.click(397., 46. + caption);
    assert_eq!(w.app.state.repo.name(), "TapTap");
    w.click(194., 46. + caption);
    w.escape();
    assert_eq!(w.app.state.draft, "尚未提交的说明");
    w.app.state.draft.clear();
    w.click(194., 46. + caption);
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
    let h = TITLE_HEIGHT as f32;
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860. + h, 1.).unwrap(),
    };
    w.wait();
    w.click(1290., 88. + h);
    w.settle();
    w.click(550., 355. + h / 2.);
    w.ctx.input.text.push_str(g.root.to_str().unwrap());
    w.frame();
    w.click(550., 455. + h / 2.);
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
    let h = TITLE_HEIGHT as f32;
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860. + h, 1.).unwrap(),
    };
    w.wait();
    w.ctx.input.pointer = Some((85., 280. + h));
    for _ in 0..2 {
        w.ctx.input.pressed = true;
        w.frame();
        w.ctx.input.released = true;
        w.frame();
    }
    w.wait();
    assert_eq!(g.status().unwrap().head.branch, "feature");
    assert_eq!(w.app.state.repo.current().branch, "feature");
    w.click(83., 307. + h);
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
        screen: Offscreen::new(1400., 860. + TITLE_HEIGHT as f32, 1.).unwrap(),
    };
    w.wait();
    w.app.state.draft = "草稿".into();
    let key = w.press_add();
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
    w.click(51., 47. + TITLE_HEIGHT as f32);
    assert_eq!(w.app.state.draft, "草稿");
}

#[test]
fn add_tab_handles_cancel_unavailable_and_busy_refresh() {
    let (_first, g) = fixture();
    let (_second, other) = fixture();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860. + TITLE_HEIGHT as f32, 1.).unwrap(),
    };
    w.wait();
    let key = w.press_add();
    w.ctx.input.file_dialog = Some((key, Vec::new()));
    w.wait();
    assert!(!w.app.state.picking_folder);
    assert_eq!(
        w.app.state.repo.root.canonicalize().unwrap(),
        g.root.canonicalize().unwrap()
    );

    let key = w.press_add();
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
