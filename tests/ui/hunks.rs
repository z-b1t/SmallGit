use super::*;

#[test]
fn split_previews_pair_changes_and_keep_the_original_hunks() {
    let (_tmp, g) = fixture();
    let path = g.root.join("score.ts");
    let base: String = (1..=70).map(|n| format!("score += {n}\n")).collect();
    fs::write(&path, &base).unwrap();
    g.read(&["add", "."]).unwrap();
    g.read(&["commit", "-qm", "base"]).unwrap();
    let first = base.replace("score += 4\n", "score += bonus\nscore += coins\n");
    let bonus: String = (1..=26).map(|i| format!("reward({i})\n")).collect();
    let edited = first
        .replace("score += 16\n", "")
        .replace("score += 30", &format!("{bonus}score += 30"))
        .replace("score += 60", "return score");
    fs::write(&path, edited).unwrap();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(Theme {
            motion: 0.,
            ..colors::theme(true)
        }),
        screen: Offscreen::with_fonts(1440., 860., 1., &fonts()).unwrap(),
    };
    w.wait();
    w.screenshot("diff-unified");
    w.click_control(Role::Button, "切换到双栏预览");
    w.screenshot("diff-aligned");
    let old = w.control_rect(Role::Label, "score += 4", 0);
    let new = w.control_rect(Role::Label, "score += bonus", 0);
    assert!(old.x0 < new.x0);
    assert_eq!(old.y0, new.y0);
    let row = |w: &WindowTest, i| w.control_rect(Role::Label, "score += 5", i).y0;
    assert_eq!(row(&w, 0), row(&w, 1));
    w.ctx.input.pointer = Some((new.x0 as f32, new.y0 as f32));
    w.ctx.input.scroll = 150.;
    w.wait();
    let left = w.control_rect(Role::Label, "score += 17", 0);
    let right = w.control_rect(Role::Label, "score += 17", 1);
    assert_eq!(left.y0, right.y0);
    w.ctx.input.scroll = -1000.;
    w.wait();
    w.click_control(Role::Button, "差异显示设置");
    w.click_control(Role::MenuItemCheckBox, "显示行号");
    w.escape();
    assert!(w.control_rect(Role::Label, "score += bonus", 0).x0 < new.x0);
    w.click_control(Role::Button, "暂存区块");
    assert_eq!(g.read(&["show", ":score.ts"]).unwrap(), first.as_bytes());
    w.click_control(Role::Button, "切换到单栏预览");
    w.control_rect(Role::Button, "切换到双栏预览", 0);
}

#[test]
fn reverse_history_uses_the_clicked_file_and_selected_hunk() {
    let (_tmp, g) = fixture();
    for value in ["before", "after"] {
        for path in ["a.txt", "b.txt"] {
            fs::write(g.root.join(path), format!("{path} {value}\n")).unwrap();
        }
        g.read(&["add", "."]).unwrap();
        g.read(&["commit", "-qm", value]).unwrap();
    }
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(Theme {
            motion: 0.,
            ..theme()
        }),
        screen: Offscreen::with_fonts(1400., 860., 1., &fonts()).unwrap(),
    };
    w.wait();
    w.app.state.select(Some(0));
    w.wait();
    let read = |name: &str| fs::read_to_string(g.root.join(name)).unwrap();
    assert_eq!(w.app.state.selected_file().unwrap().path, "a.txt");
    w.screenshot("history-reverse");
    let b = w.control_rect(Role::Label, "b.txt", 0);
    w.context(b.x0 as f32 + 8., b.y0 as f32 + 5.);
    w.screenshot("history-reverse-menu");
    w.click_control(Role::MenuItem, "回滚整个文件…");
    w.click_control(Role::Button, "确认回滚");
    assert_eq!(read("b.txt"), "b.txt before\n");
    assert_eq!(read("a.txt"), "a.txt after\n");
    w.app.state.select(Some(0));
    w.wait();
    w.click_control(Role::Button, "回滚区块");
    w.click_control(Role::Button, "取消");
    assert_eq!(read("a.txt"), "a.txt after\n");
    w.click_control(Role::Button, "回滚区块");
    w.screenshot("history-reverse-confirm");
    w.click_control(Role::Button, "确认回滚");
    assert_eq!(read("a.txt"), "a.txt before\n");
    assert_eq!(g.status().unwrap().work.len(), 2);
    assert!(g.status().unwrap().staged.is_empty());
}

#[test]
fn workspace_hunks_keep_the_index_and_worktree_separate() {
    let (_tmp, g) = fixture();
    let path = "开发说明.md";
    let file = g.root.join(path);
    let base: String = (1..=24).map(|i| format!("说明第 {i} 行\n")).collect();
    fs::write(&file, &base).unwrap();
    g.read(&["add", "--", path]).unwrap();
    g.read(&["commit", "-qm", "加入开发说明"]).unwrap();
    let first = base.replace("说明第 2 行", "本地启动方式");
    let last = base.replace("说明第 23 行", "构建与发布");
    let both = first.replace("说明第 23 行", "构建与发布");
    fs::write(&file, &both).unwrap();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::with_fonts(1400., 860., 1., &fonts()).unwrap(),
    };
    w.wait();
    assert!(!w.app.state.files_only);
    assert_eq!(w.app.state.patch.headers.len(), 2);
    let edge = w.control_rect(Role::Button, "差异显示设置", 0).x1;
    assert_eq!(edge, 1396.);
    assert_eq!(w.control_rect(Role::Button, "丢弃区块", 1).x1, edge);
    w.screenshot("workspace-hunks");
    w.screen = Offscreen::with_fonts(1400., (588 + MENU_HEIGHT) as f32, 1., &fonts()).unwrap();
    w.wait();
    w.screenshot("workspace-hunks-scrollbar");
    let bar_edge = w.control_rect(Role::Button, "差异显示设置", 0).x1;
    assert_eq!(w.control_rect(Role::Button, "丢弃区块", 0).x1, bar_edge);
    assert!(bar_edge < edge);
    w.screen = Offscreen::with_fonts(1400., 860., 1., &fonts()).unwrap();
    w.wait();
    w.click_nth(Role::Button, "暂存区块", 1);
    let index = || g.read(&["show", &format!(":{path}")]).unwrap();
    assert_eq!(index(), last.as_bytes());
    assert_eq!(fs::read_to_string(&file).unwrap(), both);
    w.app.state.choose(Source::Index, 0);
    w.wait();
    w.screenshot("index-hunk");
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("丢弃区块"))
    );
    w.click_control(Role::Button, "取消暂存区块");
    assert_eq!(index(), base.as_bytes());
    assert_eq!(fs::read_to_string(&file).unwrap(), both);
    w.click_control(Role::Button, "暂存区块");
    w.click_control(Role::Button, "丢弃区块");
    w.settle();
    assert_eq!(fs::read_to_string(&file).unwrap(), both);
    w.click_control(Role::Button, "确认丢弃");
    assert_eq!(fs::read_to_string(&file).unwrap(), first);
    assert_eq!(index(), first.as_bytes());
    w.app.state.select(Some(0));
    w.wait();
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| matches!(n.label(), Some("暂存区块" | "取消暂存区块" | "丢弃区块")))
    );
}

#[test]
fn hunk_buttons_stay_visible_when_scrolling_wide_diffs() {
    let (_tmp, g) = fixture();
    g.read(&["config", "core.autocrlf", "true"]).unwrap();
    let path = g.root.join("script.cs");
    let long = format!("{}END_MARKER", "x".repeat(15_900));
    let before = format!("class Item {{\r\n    // {long}\r\n    int count = 1;\r\n}}\r\n");
    fs::write(&path, &before).unwrap();
    g.read(&["add", "script.cs"]).unwrap();
    g.read(&["commit", "-qm", "脚本"]).unwrap();
    fs::write(&path, before.replace("= 1", "= 2")).unwrap();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(Theme {
            motion: 0.,
            ..theme()
        }),
        screen: Offscreen::with_fonts(960., 620., 1., &fonts()).unwrap(),
    };
    w.wait();
    w.ctx.input.shortcuts.push(Shortcut::command('1'));
    w.wait();
    let button_x = |w: &WindowTest| {
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .map(|(_, n)| n)
            .find(|n| n.role() == Role::Button && n.label() == Some("丢弃区块"))
            .unwrap()
            .bounds()
            .unwrap()
            .x0
    };
    let original_x = button_x(&w);
    assert!(original_x > 800. && original_x < 930.);
    w.ctx.input.pointer = Some((812., 265.));
    w.ctx.input.scroll_x = 250_000.;
    w.frame();
    w.settle();
    w.screenshot("hunk-scrolled");
    assert!(w.ctx.accessibility().nodes.iter().any(|(_, node)| {
        node.value()
            .or(node.label())
            .is_some_and(|s| s.ends_with("END_MARKER") && s.len() < 1024)
    }));
    assert!(
        w.app
            .state
            .patch
            .lines
            .iter()
            .any(|line| line.text.ends_with(&long))
    );
    assert!((original_x - button_x(&w)).abs() < 2.);
    let toggle = w.control_rect(Role::Button, "切换到双栏预览", 0);
    w.click_control(Role::Button, "切换到双栏预览");
    assert_eq!(toggle, w.control_rect(Role::Button, "切换到单栏预览", 0));
    let button = button_x(&w);
    w.ctx.input.pointer = Some((812., 265.));
    w.ctx.input.scroll_x = 250_000.;
    w.wait();
    w.screenshot("split-scrolled");
    assert!((button - button_x(&w)).abs() < 0.01);
    assert_eq!(
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .filter(|(_, n)| {
                n.value()
                    .is_some_and(|s| s.ends_with("END_MARKER") && s.len() < 1024)
            })
            .count(),
        2
    );
    w.click_control(Role::Button, "暂存区块");
    assert_eq!(g.status().unwrap().staged.len(), 1);
    w.click_control(Role::Button, "取消暂存区块");
    w.click_control(Role::Button, "丢弃区块");
    w.settle();
    w.click_control(Role::Button, "确认丢弃");
    assert_eq!(fs::read_to_string(path).unwrap(), before);
}
