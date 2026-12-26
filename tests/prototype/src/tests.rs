use super::*;
use cpui::{Context, Offscreen};

#[test]
fn select_commit_and_return_to_workspace() {
    let mut app = Preview::default();
    let mut target = Offscreen::new(1512., 942., 1.).unwrap();
    let mut ctx = Context::new(theme());
    ctx.frame(&mut target, &mut app);
    let mut click = |x, y, app: &mut Preview| {
        ctx.input.pointer = Some((x, y));
        ctx.input.pressed = true;
        ctx.frame(&mut target, app);
        ctx.input.released = true;
        ctx.frame(&mut target, app);
        ctx.frame(&mut target, app);
    };
    click(660., 273., &mut app);
    assert_eq!(app.view.row, 3);
    click(660., 198., &mut app);
    assert_eq!(app.view.row, 0);
    click(340., 747., &mut app);
    assert_eq!(app.view.file, 2);
    click(690., 747., &mut app);
    assert!(app.view.staged[2]);
    click(70., 173., &mut app);
    assert!(app.view.files_only);
    click(70., 201., &mut app);
    assert!(!app.view.files_only);
}

#[test]
fn both_selections_render_at_different_scales() {
    for (width, height, scale) in [(960., 620., 1.25), (1216., 720., 1.5), (1512., 942., 1.)] {
        let mut app = Preview::default();
        let mut target = Offscreen::new(width, height, scale).unwrap();
        let mut ctx = Context::new(theme());
        ctx.frame(&mut target, &mut app);
        let shot = target.snapshot();
        assert_eq!(shot.width as f32, width * scale);
        assert_eq!(shot.height as f32, height * scale);
        assert!(shot.pixels.iter().any(|p| p & 0xffffff == 0x2079dd));
        app.view.row = 3;
        assert!(ctx.frame(&mut target, &mut app).drawn);
    }
}
