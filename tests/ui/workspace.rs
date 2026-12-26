use super::*;

#[test]
fn real_workspace_interactions() {
    let (_tmp, g) = fixture();
    let caption = TITLE_HEIGHT as f32;
    let mut w = WindowTest {
        app: Desktop::new(None),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860. + caption, 1.).unwrap(),
    };
    w.wait();
    w.screenshot("welcome");
    prepare(&g);
    w.app.state.open_path(g.root.clone());
    w.wait();
    w.screenshot("workspace");
    assert_eq!(w.app.state.patch.adds, 3);
    assert_eq!(w.app.state.patch.dels, 4);
    assert_eq!(w.app.state.repo.log.len(), 10);
    w.click(600., 223. + caption);
    assert_eq!(w.app.state.commit, Some(0));
    assert_eq!(w.app.state.files.len(), 1);
    w.screenshot("history");
    w.click(480., 198. + caption);
    assert_eq!(w.app.state.commit, None);
    w.click(654., 670. + caption);
    assert_eq!(g.status().unwrap().staged.len(), 2);
    assert_eq!(w.app.state.repo.status.staged.len(), 2);
    assert_eq!(w.app.state.selected.as_ref().unwrap().0, Source::Index);
    w.click(40., 88. + caption);
    assert!(w.app.state.files_only);
    w.ctx.input.text.push_str("测试界面提交");
    w.frame();
    assert_eq!(w.app.state.draft, "测试界面提交");
    std::thread::sleep(Duration::from_millis(230));
    w.frame();
    w.screenshot("commit");
    w.click_control(Role::Button, "提交选项…");
    w.settle();
    w.screenshot("commit-options");
    w.escape();
    w.click_control(Role::Button, "提交");
    assert_eq!(
        g.text(&["log", "-1", "--format=%s"]).unwrap(),
        "测试界面提交"
    );
    assert!(w.app.state.draft.is_empty());
    assert!(w.app.state.repo.status.staged.is_empty());
    assert_eq!(g.status().unwrap().work.len(), 2);
    w.click(70., 202. + caption);
    assert!(!w.app.state.files_only);
    w.app.state.select(Some(1));
    w.frame();
    w.app.state.select(Some(3));
    w.frame();
    w.app.state.select(None);
    w.wait();
    assert_eq!(w.app.state.selected_file().unwrap().path, "README.md");
    assert_eq!(w.app.state.patch.adds, 2);
    w.screen = Offscreen::new(960., 620. + caption, 1.25).unwrap();
    w.frame();
    w.frame();
    w.screenshot("compact");
}

#[cfg(windows)]
#[test]
fn blue_caption_and_window_controls() {
    let mut app = Desktop::new(None);
    let mut ctx = Context::new(theme());
    let mut target = Offscreen::new(1000., 680., 1.).unwrap();
    ctx.frame(&mut target, &mut app);
    ctx.frame(&mut target, &mut app);
    let pixels = &target.snapshot().pixels;
    for y in [0, 15, 29, 30, 40] {
        assert_eq!(pixels[y * 1000 + 500] & 0xffffff, 0x0b489f);
    }
    let mut click = |ctx: &mut Context, x| {
        ctx.input.pointer = Some((x, 15.));
        ctx.input.pressed = true;
        ctx.frame(&mut target, &mut app);
        ctx.input.released = true;
        ctx.frame(&mut target, &mut app)
    };
    assert!(click(&mut ctx, 885.).minimize_window);
    assert_eq!(click(&mut ctx, 931.).window_maximized, Some(true));
    ctx.set_window_maximized(true);
    assert_eq!(click(&mut ctx, 931.).window_maximized, Some(false));
    assert!(click(&mut ctx, 977.).request_close);
}
