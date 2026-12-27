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
