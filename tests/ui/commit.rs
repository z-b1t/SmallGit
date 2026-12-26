use super::*;

#[test]
fn file_status_actions_and_amend() {
    let (_tmp, g) = fixture();
    prepare(&g);
    let h = TITLE_HEIGHT as f32;
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860. + h, 1.).unwrap(),
    };
    w.wait();
    w.click(80., 174. + h);
    assert!(w.app.state.files_only);
    w.screenshot("file-status");
    w.click_control(Role::Button, "暂存区块");
    assert_eq!(g.status().unwrap().staged.len(), 2);
    w.click_control(Role::Button, "取消暂存区块");
    assert_eq!(g.status().unwrap().staged.len(), 1);
    w.click_control(Role::Button, "丢弃区块");
    w.escape();
    assert_eq!(g.status().unwrap().work.len(), 3);
    w.click_control(Role::Button, "暂存所选");
    assert_eq!(g.status().unwrap().staged.len(), 2);
    w.click_control(Role::Button, "取消所有暂存");
    assert!(g.status().unwrap().staged.is_empty());
    w.click_control(Role::CheckBox, "修改最后一次提交");
    assert!(w.app.state.editor.options.amend);
    assert_eq!(w.app.state.draft, "优化背包物品的堆叠逻辑");
    w.click_control(Role::CheckBox, "修改最后一次提交");
    assert!(w.app.state.draft.is_empty());
    w.click(325., 470. + h);
    w.ctx.input.command = true;
    w.click(325., 494. + h);
    w.ctx.input.command = false;
    assert_eq!(w.app.state.editor.marked.len(), 2);
    w.click_control(Role::Button, "暂存所选");
    assert_eq!(g.status().unwrap().staged.len(), 2);
    w.click_control(Role::Button, "取消所有暂存");
    w.click(1240., 135. + h);
    w.ctx.input.text.push_str("readme");
    w.wait();
    assert_eq!(w.app.state.selected_file().unwrap().path, "README.md");
    w.click_control(Role::Button, "暂存所有");
    assert_eq!(g.status().unwrap().staged.len(), 1);
    assert_eq!(g.status().unwrap().staged[0].path, "README.md");
    w.app.state.editor.search.clear();
    w.app.state.select(None);
    w.wait();
    w.screen = Offscreen::new(960., 620. + h, 1.25).unwrap();
    w.settle();
    w.screenshot("file-status-compact");
}

#[test]
fn inline_commit_then_push_to_local_upstream() {
    let (tmp, g) = fixture();
    fs::write(g.root.join("demo"), "old\n").unwrap();
    g.read(&["add", "demo"]).unwrap();
    g.read(&["commit", "-qm", "first"]).unwrap();
    let bare = tmp.0.join("test.git");
    g.read(&["init", "--bare", "-b", "main", bare.to_str().unwrap()])
        .unwrap();
    g.read(&["remote", "add", "origin", bare.to_str().unwrap()])
        .unwrap();
    g.read(&["push", "-u", "origin", "main"]).unwrap();
    fs::write(g.root.join("demo"), "new\n").unwrap();
    g.read(&["add", "demo"]).unwrap();
    let h = TITLE_HEIGHT as f32;
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860. + h, 1.).unwrap(),
    };
    w.wait();
    w.click(40., 88. + h);
    w.ctx.input.text.push_str("从底部提交并推送");
    w.frame();
    w.click_control(Role::CheckBox, "立即推送变更到 origin/main");
    w.click_control(Role::Button, "提交");
    w.settle();
    assert_eq!(g.text(&["log", "-1", "--format=%s"]).unwrap(), "first");
    w.click_control(Role::Button, "确认提交");
    assert!(w.app.state.draft.is_empty());
    assert!(!w.app.state.editor.push);
    assert_eq!(
        Git::new(bare).text(&["log", "-1", "--format=%s"]).unwrap(),
        "从底部提交并推送"
    );
}
