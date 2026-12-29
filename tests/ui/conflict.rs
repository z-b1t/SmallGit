use super::*;

const ITEMS: [&str; 6] = [
    "打开外部合并工具",
    "使用 我的版本 解决冲突",
    "使用 他人版本 解决冲突",
    "重新合并",
    "标记为已解决",
    "标记为未解决",
];

fn context(w: &mut WindowTest, name: &str) {
    let rect = w.control_rect(Role::Label, name, 0);
    w.context(rect.x0 as f32 + 8., ((rect.y0 + rect.y1) * 0.5) as f32);
    #[cfg(not(target_os = "macos"))]
    w.control_rect(Role::MenuItem, "在资源管理器里打开", 0);
    #[cfg(target_os = "macos")]
    w.control_rect(Role::MenuItem, "在访达中显示", 0);
}

fn menu(w: &mut WindowTest, path: &str, enabled: [bool; 6]) {
    context(w, path);
    w.click_control(Role::MenuItem, "解决冲突");
    w.settle();
    let tree = w.ctx.accessibility();
    let rows: Vec<_> = tree
        .nodes
        .iter()
        .filter_map(|(_, n)| {
            let name = n.label()?;
            (n.role() == Role::MenuItem && ITEMS.contains(&name))
                .then_some((name, !n.is_disabled()))
        })
        .collect();
    assert_eq!(rows, ITEMS.into_iter().zip(enabled).collect::<Vec<_>>());
}

#[test]
fn conflict_menu_targets_the_right_clicked_file_and_restores_hidden_resolution() {
    let (tmp, g) = fixture();
    let path = "冲突 文件.txt";
    let file = g.root.join(path);
    let save = |text: &str| {
        fs::write(&file, text).unwrap();
        g.read(&["add", "--", path]).unwrap();
        g.read(&["commit", "-qm", text]).unwrap();
    };
    save("base");
    g.read(&["switch", "-c", "other"]).unwrap();
    save("theirs");
    g.read(&["switch", "main"]).unwrap();
    save("ours");
    assert!(g.read(&["merge", "--no-edit", "other"]).is_err());
    let before = fs::read(&file).unwrap();
    fs::write(g.root.join("normal.txt"), "keep").unwrap();
    let mut w = WindowTest {
        app: Desktop::with_library(
            Some(g.root.clone()),
            library::Library::load(Some(tmp.0.join("recent.txt"))),
        ),
        ctx: Context::new(Theme {
            motion: 0.,
            ..theme()
        }),
        screen: Offscreen::new(1200., 800., 1.).unwrap(),
    };
    w.wait();
    w.ctx.input.shortcuts.push(Shortcut::command('1'));
    w.wait();
    w.click_control(Role::Label, "normal.txt");
    menu(&mut w, "normal.txt", [false; 6]);
    w.control_rect(Role::MenuItem, "暂存文件", 0);
    w.escape();
    w.escape();
    let active = [true, true, true, true, true, false];
    menu(&mut w, path, active);
    w.click_control(Role::MenuItem, ITEMS[0]);
    assert!(!w.app.state.busy());
    assert_eq!(w.app.state.selected_file().unwrap().path, "normal.txt");
    menu(&mut w, path, active);
    w.click_control(Role::MenuItem, ITEMS[2]);
    assert_eq!(w.app.state.forms.conflict.as_ref().unwrap().path(), path);
    w.click_control(Role::Button, "取消");
    assert!(w.app.state.forms.conflict.is_none());
    assert_eq!(fs::read(&file).unwrap(), before);
    assert_eq!(g.status().unwrap().conflicts, 1);
    w.click_control(Role::Button, &format!("标记冲突已解决… {path}"));
    w.control_rect(Role::Button, "已解决并暂存", 0);
    w.escape();
    menu(&mut w, path, active);
    w.click_control(Role::MenuItem, ITEMS[1]);
    w.click_control(Role::Button, "覆盖并暂存");
    assert_eq!(fs::read_to_string(&file).unwrap(), "ours");
    let status = &w.app.state.repo.status;
    assert_eq!(status.conflicts, 0);
    assert!(status.staged.is_empty() && status.work.len() == 1);
    w.click_control(Role::Button, "已解决的冲突");
    w.click_control(Role::Button, "标记为未解决");
    w.click_control(Role::Button, "恢复冲突");
    assert_eq!(w.app.state.repo.status.conflicts, 1);
    menu(&mut w, path, active);
    w.click_control(Role::MenuItem, ITEMS[2]);
    w.click_control(Role::Button, "覆盖并暂存");
    assert_eq!(fs::read_to_string(&file).unwrap(), "theirs");
    menu(&mut w, path, [false, false, false, false, false, true]);
    w.click_control(Role::MenuItem, ITEMS[5]);
    w.click_control(Role::Button, "取消");
    assert_eq!(g.status().unwrap().staged.len(), 1);
    assert_eq!(
        fs::read_to_string(g.root.join("normal.txt")).unwrap(),
        "keep"
    );
    w.app.state.files_only = false;
    w.app.state.select(Some(0));
    w.wait();
    context(&mut w, path);
    assert!(!w.ctx.accessibility().nodes.iter().any(|(_, n)| {
        n.role() == Role::MenuItem
            && matches!(n.label(), Some("解决冲突" | "暂存文件" | "取消暂存"))
    }));
}

#[test]
fn conflict_reveal_uses_native_path_as_one_argument() {
    let (_tmp, g) = fixture();
    let path = "目录 空格/文件 [x], &.txt";
    fs::create_dir(g.root.join("目录 空格")).unwrap();
    fs::write(g.root.join(path), "text").unwrap();
    let command = external::reveal(&g, path).unwrap();
    let args: Vec<_> = command.get_args().collect();
    #[cfg(windows)]
    {
        assert_eq!(args.len(), 2);
        assert_eq!(args[0], "/select,");
        assert_eq!(args[1], g.root.join(path.replace('/', "\\")).as_os_str());
    }
    #[cfg(target_os = "macos")]
    {
        assert_eq!(command.get_program(), "/usr/bin/open");
        assert_eq!(args[0], "-R");
        assert_eq!(args[1], g.root.join(path).as_os_str());
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    assert_eq!(args[0], g.root.join("目录 空格").as_os_str());
    assert!(external::reveal(&g, "../other").is_err());
    assert!(external::reveal(&g, "missing").is_err());
}

#[test]
fn conflict_preview_resolves_blocks_inline_and_moves_to_the_next_file() {
    let (tmp, g) = fixture();
    let save = |text: &str| {
        for path in ["a.txt", "b.txt"] {
            fs::write(
                g.root.join(path),
                format!("first\nintro\ncontext\nstart\n{text}\n1\n2\n3\n4\n5\n6\n7\n8\n{text}\nend\nextra\nfooter\nlast\n"),
            )
            .unwrap();
        }
        g.read(&["add", "-A"]).unwrap();
        g.read(&["commit", "-qm", text]).unwrap();
    };
    save("base");
    g.read(&["switch", "-c", "topic"]).unwrap();
    save("incoming");
    g.read(&["switch", "main"]).unwrap();
    save("current");
    assert!(g.read(&["merge", "--no-edit", "topic"]).is_err());
    let file = g.root.join("a.txt");
    let original = fs::read_to_string(&file).unwrap();
    let mut w = WindowTest {
        app: Desktop::with_library(
            Some(g.root.clone()),
            library::Library::load(Some(tmp.0.join("recent.txt"))),
        ),
        ctx: Context::new(Theme {
            motion: 0.,
            ..theme()
        }),
        screen: Offscreen::new(1200., 800., 1.).unwrap(),
    };
    w.wait();
    w.ctx.input.shortcuts.push(Shortcut::command('1'));
    w.wait();
    w.screenshot("conflict-preview");
    w.control_rect(Role::Label, "剩余 2/2", 0);
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("手动编辑"))
    );
    assert!(
        w.app
            .state
            .patch
            .lines
            .iter()
            .any(|l| l.kind == '~' && l.text == "省略 2 行")
    );
    let lines = &w.app.state.patch.lines;
    assert_eq!(lines.first().unwrap().text, "intro");
    assert_eq!(lines.first().unwrap().old, Some(2));
    assert_eq!(lines.last().unwrap().text, "footer");
    w.click_control(Role::Button, "切换到双栏预览");
    w.screenshot("conflict-split");
    let left = w.control_rect(Role::Label, "current", 0);
    let right = w.control_rect(Role::Label, "incoming", 0);
    assert!(left.x0 < right.x0);
    assert_eq!(left.y0, right.y0);
    w.click_control(Role::Button, "差异显示设置");
    w.click_control(Role::MenuItemCheckBox, "显示行号");
    w.escape();
    assert!(w.control_rect(Role::Label, "current", 0).x0 < left.x0);
    let hidden = w.app.state.editor.hide_spaces;
    w.click_control(Role::Button, "差异显示设置");
    w.click_control(Role::MenuItemCheckBox, "显示空白字符");
    w.escape();
    assert_ne!(hidden, w.app.state.editor.hide_spaces);
    w.click_control(Role::Button, "保留当前");
    assert!(w.app.state.conflict_dirty());
    w.click_control(Role::Button, "标记冲突已解决… a.txt");
    assert!(w.app.state.forms.conflict.is_none());
    assert!(w.app.state.conflict_dirty());
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
    w.click_control(Role::Label, "b.txt");
    w.click_control(Role::Button, "取消");
    assert_eq!(w.app.state.selected_file().unwrap().path, "a.txt");
    w.click_control(Role::Button, "切换到单栏预览");
    let mut settings = (*w.app.state.settings).clone();
    settings.context = 1;
    w.app
        .tabs
        .apply_settings(&mut w.app.state, Arc::new(settings), false);
    w.wait();
    assert!(w.app.state.conflict_dirty());
    assert!(
        w.app
            .state
            .patch
            .lines
            .iter()
            .any(|l| l.text == "省略 6 行")
    );
    w.click_control(Role::Button, "撤销");
    assert!(!w.app.state.conflict_dirty());
    w.click_control(Role::Button, "保留双方");
    w.ctx.input.shortcuts.push(Shortcut::command('s'));
    w.wait();
    let saved = fs::read_to_string(&file).unwrap();
    assert!(saved.starts_with("first\nintro\ncontext\nstart\ncurrent\nincoming\n1\n"));
    assert_eq!(saved.matches("<<<<<<<").count(), 1);
    assert_eq!(g.status().unwrap().conflicts, 2);
    assert!(!w.app.state.conflict_dirty());
    w.control_rect(Role::Label, "已保留双方", 0);
    w.click_control(Role::Button, "撤销");
    assert!(w.app.state.conflict_dirty());
    w.click_control(Role::Button, "重置");
    assert!(!w.app.state.conflict_dirty());
    let lines = &w.app.state.patch.lines;
    assert!(lines.iter().any(|l| l.kind == '<' && l.text == "current"));
    assert!(lines.iter().any(|l| l.kind == '>' && l.text == "incoming"));
    w.screenshot("conflict-resolved");
    w.click_control(Role::Button, "保留传入");
    w.click_control(Role::Button, "完成解决并暂存");
    assert_eq!(
        g.text(&["show", ":a.txt"]).unwrap(),
        "first\nintro\ncontext\nstart\ncurrent\nincoming\n1\n2\n3\n4\n5\n6\n7\n8\nincoming\nend\nextra\nfooter\nlast"
    );
    assert_eq!(w.app.state.selected_file().unwrap().path, "b.txt");
    w.click_control(Role::Button, "保留传入");
    w.ctx.input.shortcuts.push(Shortcut::command('w'));
    w.wait();
    w.click_control(Role::Button, "取消");
    assert!(w.app.state.conflict_dirty());
    w.click_control(Role::Button, "重置");
    assert!(!w.app.state.conflict_dirty());
    w.click_control(Role::Button, "保留传入");
    w.click_control(Role::Button, "保留当前");
    w.click_control(Role::Button, "标记冲突已解决… b.txt");
    assert_eq!(
        g.text(&["show", ":b.txt"]).unwrap(),
        "first\nintro\ncontext\nstart\nincoming\n1\n2\n3\n4\n5\n6\n7\n8\ncurrent\nend\nextra\nfooter\nlast"
    );
    assert_eq!(g.status().unwrap().conflicts, 0);
}
