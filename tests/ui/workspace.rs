use super::*;

fn history_window(tmp: &Fixture, g: &Git) -> WindowTest {
    let library = library::Library::load(Some(tmp.0.join("recent.txt")));
    let mut w = WindowTest {
        app: Desktop::with_library(Some(g.root.clone()), library),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860., 1.).unwrap(),
    };
    w.wait();
    w
}

#[test]
fn search_all_commits_and_open_matching_files() {
    let (tmp, g) = fixture();
    prepare(&g);
    let mut w = history_window(&tmp, &g);
    w.click_control(Role::Label, "添加游戏存档与自动保存");
    let selected = w.app.state.commit;
    w.click_control(Role::Label, "搜索");
    assert!(w.app.state.log().is_empty());
    assert!(w.app.state.commit.is_none());
    assert!(w.app.state.search.due.is_none());
    w.screenshot("search-empty");
    let search = |w: &mut WindowTest, query: &str| {
        w.ctx.input.shortcuts.push(Shortcut::command('f'));
        w.frame();
        w.ctx.input.text.push_str(query);
        w.frame();
        w.ctx.input.keys.push(Key::Enter);
        w.wait();
    };
    search(&mut w, "   ");
    assert!(w.app.state.log().is_empty());
    search(&mut w, "config.JSON");
    assert_eq!(w.app.state.log().len(), 2);
    assert_eq!(
        w.app.state.selected_file().unwrap().path,
        "Assets/Config.json"
    );
    assert_eq!(w.app.state.details.info.message.trim(), "设置游戏目标帧率");
    w.screenshot("search-files");
    w.ctx.input.keys.push(Key::SelectAll);
    w.frame();
    w.ctx.input.keys.push(Key::Backspace);
    w.wait();
    assert!(w.app.state.log().is_empty());
    assert!(w.app.state.search.due.is_none());
    assert!(w.app.state.commit.is_none() && w.app.state.files.is_empty());
    assert!(w.app.state.patch.lines.is_empty());
    w.click_control(Role::ComboBox, "搜索范围");
    w.settle();
    w.click_control(Role::ListBoxOption, "提交信息");
    assert!(w.app.state.log().is_empty());
    search(&mut w, "背包");
    assert_eq!(w.app.state.log().len(), 2);
    w.click_control(Role::ComboBox, "搜索范围");
    w.settle();
    w.click_control(Role::ListBoxOption, "作者");
    search(&mut w, "用户 b");
    assert_eq!(w.app.state.log().len(), 2);
    w.click_control(Role::Button, "搜索日期范围");
    w.settle();
    let today = cpui::Date::today().to_string();
    w.click_control(Role::Button, &today);
    w.click_control(Role::Button, &today);
    w.settle();
    assert_eq!(w.app.state.log().len(), 2);
    w.screenshot("search-author");
    w.click_control(Role::Button, "搜索日期范围");
    w.settle();
    w.click_control(Role::Button, "清除日期筛选");
    w.click_control(Role::Label, "提交历史");
    assert_eq!(w.app.state.commit, selected);
    assert_eq!(w.app.state.log().len(), 10);
    w.click_control(Role::Label, "搜索");
    assert!(w.app.state.log().is_empty());
}

#[test]
fn history_branch_filter_changes_only_the_view() {
    let (tmp, g) = fixture();
    let commit = |msg: &str| g.read(&["commit", "--allow-empty", "-qm", msg]).unwrap();
    commit("共同起点");
    g.read(&["switch", "-c", "feature/ui"]).unwrap();
    commit("界面改动");
    g.read(&["switch", "main"]).unwrap();
    commit("主线改动");
    let mut w = history_window(&tmp, &g);
    let open = |w: &mut WindowTest| {
        w.click_control(Role::ComboBox, "查看分支");
        w.settle();
    };
    assert_eq!(w.app.state.log().len(), 3);
    open(&mut w);
    w.screenshot("history-branches");
    w.click_control(Role::ListBoxOption, "feature/ui");
    assert_eq!(w.app.state.log().len(), 2);
    assert_eq!(w.app.state.log()[0].subject, "界面改动");
    assert_eq!(g.status().unwrap().head.branch, "main");
    open(&mut w);
    w.click_control(Role::ListBoxOption, "当前分支");
    assert_eq!(w.app.state.log().len(), 2);
    assert_eq!(w.app.state.log()[0].subject, "主线改动");
    w.app.state.request(Job::Write(Action::Switch {
        branch: "feature/ui".into(),
        create: false,
    }));
    w.wait();
    assert_eq!(w.app.state.log().len(), 2);
    assert_eq!(w.app.state.log()[0].subject, "界面改动");
    open(&mut w);
    w.click_control(Role::ListBoxOption, "所有分支");
    assert_eq!(w.app.state.log().len(), 3);
    assert_eq!(g.status().unwrap().head.branch, "feature/ui");
}

#[test]
fn history_appends_one_page_each_time_the_list_reaches_the_end() {
    let (tmp, g) = fixture();
    let total = git::PAGE * 2 + 5;
    let mut data = String::new();
    for n in 0..total {
        let msg = format!("提交 {n}");
        let author = match n {
            100 => "Alice",
            _ => "Test",
        };
        data.push_str(&format!(
            "commit refs/heads/main\ncommitter {author} <test@example.invalid> {} +0000\ndata {}\n{msg}\n\n",
            1700000000 + n, msg.len()
        ));
    }
    g.run(
        &["fast-import", "--quiet"],
        Some(data.as_bytes()),
        1024,
        false,
    )
    .unwrap();
    let mut w = history_window(&tmp, &g);
    w.click_control(Role::Label, &format!("提交 {}", total - 1));
    w.ctx.input.pointer = Some((600., 230.));
    for (scroll, count) in [(100., git::PAGE), (20000., git::PAGE * 2), (20000., total)] {
        w.ctx.input.scroll = scroll;
        w.wait();
        assert_eq!(w.app.state.repo.log.len(), count);
        assert_eq!(w.app.state.commit, Some(0));
    }
    assert!(!w.app.state.repo.more);
    w.ctx.input.shortcuts.push(Shortcut::command('f'));
    w.frame();
    w.ctx.input.text.push_str("提交 100");
    w.wait();
    assert_eq!(w.app.state.commit, Some(total - 101));
    assert_eq!(w.app.state.history_rows.len(), total);
    w.control_rect(Role::Label, "提交 100", 0);

    let mut w = history_window(&tmp, &g);
    w.ctx.input.shortcuts.push(Shortcut::command('3'));
    w.wait();
    w.ctx.input.text.push_str("提交");
    w.frame();
    w.ctx.input.keys.push(Key::Enter);
    w.wait();
    assert_eq!(w.app.state.log().len(), git::PAGE);
    w.ctx.input.pointer = Some((600., 230.));
    w.ctx.input.scroll = 20000.;
    w.wait();
    assert_eq!(w.app.state.log().len(), git::PAGE * 2);
    assert_eq!(w.app.state.log()[git::PAGE].subject, "提交 204");
    w.ctx.input.keys.push(Key::SelectAll);
    w.frame();
    w.ctx.input.text.push_str("Alice");
    w.frame();
    w.ctx.input.keys.push(Key::Enter);
    w.wait();
    assert_eq!(w.app.state.log().len(), 1);
    assert_eq!(w.app.state.log()[0].subject, "提交 100");
    w.ctx.input.shortcuts.push(Shortcut::command('2'));
    w.wait();
    w.app.state.filter.selected_authors.insert("Alice".into());
    w.app.state.reindex();
    w.ctx.input.shortcuts.push(Shortcut::command('f'));
    w.frame();
    w.ctx.input.text.push_str("提交 100");
    w.ctx.input.pointer = Some((600., 230.));
    w.wait();
    assert!(w.app.state.history_rows.is_empty());
    assert!(w.app.state.find.hits.is_empty());
    assert_eq!(w.app.state.repo.log.len(), git::PAGE);
    for count in [git::PAGE * 2, total] {
        w.ctx.input.scroll = 100.;
        w.wait();
        assert_eq!(w.app.state.repo.log.len(), count);
        assert_eq!(w.app.state.history_rows.len(), 1);
        assert_eq!(w.app.state.find.hits, w.app.state.history_rows);
    }
}

#[test]
fn history_find_navigates_without_filtering_and_respects_author_and_dates() {
    let (tmp, g) = fixture();
    let today = cpui::Date::today();
    let first = cpui::Date::new(today.year(), today.month(), 1).unwrap();
    let days = cpui::Date::new(1970, 1, 1).unwrap().days_until(first);
    let mut data = String::new();
    for (n, (author, msg)) in [
        ("Alice", "Fix cache"),
        ("Bob", "更新说明"),
        ("Alice", "prefix 匹配"),
        ("Carol", "fix cache fix"),
    ]
    .into_iter()
    .enumerate()
    {
        data.push_str(&format!(
            "commit refs/heads/main\ncommitter {author} <test@example.invalid> {} +0000\ndata {}\n{msg}\nM 100644 inline file.txt\ndata {}\n{msg}\n\n",
            (days + n as i64) * 86400, msg.len(), msg.len()
        ));
    }
    g.run(
        &["fast-import", "--quiet"],
        Some(data.as_bytes()),
        1024,
        false,
    )
    .unwrap();
    let mut w = history_window(&tmp, &g);
    let find = |w: &mut WindowTest, query: &str| {
        w.ctx.input.shortcuts.push(Shortcut::command('f'));
        w.frame();
        w.ctx.input.text.push_str(query);
        w.wait();
    };
    find(&mut w, "fix");
    assert_eq!(w.app.state.history_rows, [0, 1, 2, 3]);
    assert_eq!(w.app.state.find.hits, [0, 1, 3]);
    assert_eq!(w.app.state.commit, Some(0));
    w.ctx.input.keys.push(Key::Enter);
    w.wait();
    assert_eq!(w.app.state.commit, Some(1));
    w.screenshot("history-find");
    w.ctx.input.shift = true;
    w.ctx.input.keys.push(Key::Enter);
    w.wait();
    w.ctx.input.shift = false;
    assert_eq!(w.app.state.commit, Some(0));
    w.click_control(Role::Button, "上一个");
    assert_eq!(w.app.state.commit, Some(3));
    assert_eq!(w.app.state.details.info.message.trim(), "Fix cache");
    w.click_control(Role::Button, "下一个");
    assert_eq!(w.app.state.commit, Some(0));
    w.click_control(Role::Button, "全字匹配");
    assert_eq!(w.app.state.find.hits, [0, 3]);
    w.click_control(Role::Button, "区分大小写");
    assert_eq!(w.app.state.find.hits, [0]);
    w.click_control(Role::Button, "使用正则表达式");
    find(&mut w, "[");
    assert!(w.app.state.find.hits.is_empty());
    assert_eq!(w.app.state.history_rows.len(), 4);
    find(&mut w, "^Alice$|^Fix");
    assert_eq!(w.app.state.find.hits, [1, 3]);
    w.click_control(Role::Button, "全字匹配");
    let tail = w.app.state.repo.log[2].oid[32..].to_owned();
    find(&mut w, &tail);
    assert_eq!(w.app.state.commit, Some(2));
    w.screenshot("history-find-hash");
    find(&mut w, "Alice");
    w.click_control(Role::Button, "筛选作者");
    w.settle();
    w.screenshot("history-filter-author");
    w.click_control(Role::CheckBox, "Bob");
    assert_eq!(w.app.state.history_rows, [2]);
    w.click_control(Role::TextInput, "搜索作者");
    w.ctx.input.text.push_str("ali");
    w.wait();
    assert!(
        !w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| { node.role() == Role::CheckBox && node.label() == Some("Bob") })
    );
    w.click_control(Role::CheckBox, "Alice");
    w.settle();
    assert_eq!(w.app.state.history_rows, [1, 2, 3]);
    assert_eq!(w.app.state.find.hits, [1, 3]);
    w.click_control(Role::Button, "筛选日期");
    w.settle();
    w.screenshot("history-filter-date");
    w.click_control(Role::Button, &first.add_days(1).to_string());
    w.click_control(Role::Button, &first.add_days(2).to_string());
    w.settle();
    assert_eq!(w.app.state.history_rows, [1, 2]);
    assert_eq!(w.app.state.find.hits, [1]);
    w.screenshot("history-filter");
    w.click_control(Role::Button, "筛选作者");
    w.settle();
    w.screenshot("history-filter-author-multiple");
    w.click_control(Role::CheckBox, "Bob");
    assert_eq!(w.app.state.history_rows, [1]);
    w.click_control(Role::MenuItemCheckBox, "全部作者");
    assert_eq!(w.app.state.history_rows, [1, 2]);
    assert_eq!(w.app.state.find.hits, [1]);
    w.click_control(Role::Button, "筛选日期");
    w.settle();
    w.click_control(Role::Button, "清除日期筛选");
    assert_eq!(w.app.state.history_rows.len(), 4);
    assert_eq!(w.app.state.find.hits, [1, 3]);
    w.escape();
    assert!(!w.app.state.find.open);
    assert!(w.app.state.find.hits.is_empty());
    w.ctx.input.pointer = None;
    w.screen = Offscreen::new(960., 620., 1.).unwrap();
    w.wait();
    find(&mut w, "更新");
    assert_eq!(w.app.state.commit, Some(2));
    w.screenshot("history-find-compact");
    w.ctx.input.shortcuts.push(Shortcut::command('3'));
    w.wait();
    w.click_control(Role::Button, "搜索日期范围");
    w.settle();
    w.click_control(Role::Button, &first.add_days(1).to_string());
    w.click_control(Role::Button, &first.add_days(2).to_string());
    w.wait();
    assert!(w.app.state.log().is_empty());
    find(&mut w, "example.invalid");
    w.ctx.input.keys.push(Key::Enter);
    w.wait();
    assert_eq!(w.app.state.log().len(), 2);
    assert_eq!(w.app.state.log()[0].subject, "prefix 匹配");
    assert_eq!(w.app.state.log()[1].subject, "更新说明");
    w.screenshot("search-range-compact");
}

#[test]
fn history_only_shows_a_worktree_row_for_pending_files() {
    let (tmp, g) = fixture();
    g.read(&["commit", "--allow-empty", "-qm", "初始提交"])
        .unwrap();
    let mut w = history_window(&tmp, &g);
    let has = |w: &WindowTest, text: &str| {
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.value() == Some(text))
    };
    assert!(!has(&w, "工作区干净") && !has(&w, "未提交的更改"));
    assert!(w.app.state.repo.log[0].graph.incoming.is_empty());
    let first = w.control_rect(Role::Label, "初始提交", 0).y0;
    w.click_control(Role::Label, "初始提交");
    assert_eq!(w.app.state.commit, Some(0));
    fs::write(g.root.join("new.txt"), "new").unwrap();
    w.app.state.refresh();
    w.wait();
    assert_eq!(w.app.state.repo.log[0].graph.incoming.len(), 1);
    assert_eq!(w.control_rect(Role::Label, "未提交的更改", 0).y0, first);
    w.click_control(Role::Label, "未提交的更改");
    assert_eq!(w.app.state.commit, None);
    w.click_control(Role::Button, "暂存所有");
    assert!(w.app.state.repo.status.work.is_empty());
    assert!(has(&w, "未提交的更改"));
    g.read(&["commit", "-qm", "加入文件"]).unwrap();
    w.app.state.refresh();
    w.wait();
    assert!(!has(&w, "未提交的更改") && !has(&w, "工作区干净"));
    assert_eq!(w.control_rect(Role::Label, "加入文件", 0).y0, first);
    w.screenshot("history-clean");
}

#[test]
fn history_header_resizes_the_matching_columns() {
    let (tmp, g) = fixture();
    g.read(&["commit", "--allow-empty", "-qm", "第一条记录"])
        .unwrap();
    g.read(&["commit", "--allow-empty", "-qm", "第二条记录"])
        .unwrap();
    g.read(&["switch", "--detach", "HEAD~1"]).unwrap();
    let mut w = history_window(&tmp, &g);
    let handles = |w: &WindowTest| {
        let header = w.control_rect(Role::Label, "图谱", 0);
        let mut bars: Vec<_> = w
            .ctx
            .accessibility()
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Splitter)
            .filter_map(|(_, n)| n.bounds())
            .filter(|r| r.y0 <= header.y0 && r.y1 >= header.y1 && r.height() < 40.)
            .collect();
        bars.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        bars
    };
    let row = &w.app.state.repo.log[1];
    assert_eq!(row.oid, w.app.state.repo.current().oid);
    let labels = [
        row.subject.clone(),
        row.date.clone(),
        row.author.clone(),
        git::short(&row.oid).to_owned(),
    ];
    for (i, label) in labels.iter().enumerate() {
        let bars = handles(&w);
        assert_eq!(bars.len(), 4);
        let bar = bars[i];
        let x = (bar.x0 + bar.x1) as f32 * 0.5;
        let y = (bar.y0 + bar.y1) as f32 * 0.5;
        let before = w.control_rect(Role::Label, label, 0).x0;
        let delta = if i == 0 { 460. } else { -40. };
        w.ctx.input.pointer = Some((x, y));
        w.ctx.input.pressed = true;
        w.frame();
        w.ctx.input.pointer = Some((x + delta, y));
        w.ctx.input.down = true;
        w.frame();
        w.ctx.input.down = false;
        w.ctx.input.released = true;
        w.wait();
        let after = w.control_rect(Role::Label, label, 0).x0;
        assert_eq!(after - before, f64::from(delta), "{label}");
        assert_eq!(after, handles(&w)[i].x1);
    }
    assert_eq!(w.app.state.commit, None);
    w.click_control(Role::Label, "第二条记录");
    assert_eq!(w.app.state.commit, Some(0));
    w.screenshot("history-resized");
    let wide = handles(&w);
    w.screen = Offscreen::new(960., 620., 1.25).unwrap();
    w.wait();
    w.screenshot("history-resized-compact");
    assert_eq!(handles(&w).len(), 4);
    assert!(w.control_rect(Role::Label, &labels[3], 0).x1 <= 960.);
    w.screen = Offscreen::new(1400., 860., 1.).unwrap();
    w.wait();
    assert_eq!(handles(&w), wide);
}

#[test]
fn history_and_file_status_share_staging_layout_and_filter() {
    let (_tmp, g) = fixture();
    prepare(&g);
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(960., 620., 1.).unwrap(),
    };
    w.wait();
    let layout = |w: &WindowTest| {
        [
            "文件列表显示方式",
            "取消所有暂存",
            "暂存所选",
            "暂存文件 README.md",
            "差异显示设置",
            "暂存区块",
        ]
        .map(|label| {
            let r = w.control_rect(Role::Button, label, 0);
            (r.x0, r.width(), r.height())
        })
    };
    let history = layout(&w);
    w.click_control(Role::TextInput, "筛选更改的文件");
    w.ctx.input.text.push_str("readme");
    w.wait();
    assert_eq!(w.app.state.selected_file().unwrap().path, "README.md");
    w.ctx.input.shortcuts.push(Shortcut::command('1'));
    w.wait();
    assert!(w.app.state.files_only);
    assert_eq!(layout(&w), history);
    assert_eq!(w.app.state.selected_file().unwrap().path, "README.md");
    w.ctx.input.shortcuts.push(Shortcut::command('2'));
    w.wait();
    w.click_control(Role::Label, "优化背包物品的堆叠逻辑");
    assert_eq!(w.app.state.commit, Some(0));
    w.click_control(Role::Label, "未提交的更改");
    assert_eq!(w.app.state.editor.search, "readme");
    assert_eq!(w.app.state.selected_file().unwrap().path, "README.md");
    w.click_control(Role::Button, "暂存所有");
    assert_eq!(g.status().unwrap().staged.len(), 2);
    assert_eq!(w.app.state.selected.as_ref().unwrap().0, Source::Index);
    assert_eq!(w.app.state.selected_file().unwrap().path, "README.md");
}

#[test]
fn real_workspace_interactions() {
    let (_tmp, g) = fixture();
    let mut w = WindowTest {
        app: Desktop::new(None),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860., 1.).unwrap(),
    };
    w.wait();
    w.screenshot("welcome");
    prepare(&g);
    w.app.state.open_path(g.root.clone());
    w.wait();
    w.screenshot("workspace");
    let file_menu = w.control_rect(Role::Label, "文件", 0);
    assert!(file_menu.x0 < 24. && file_menu.y1 <= MENU_HEIGHT as f64);
    let tab = w.control_rect(Role::Label, "TapTap", 0);
    assert!(tab.y0 >= MENU_HEIGHT as f64 && tab.y1 <= (MENU_HEIGHT + TAB_HEIGHT) as f64);
    assert_eq!(w.app.state.patch.adds, 3);
    assert_eq!(w.app.state.patch.dels, 4);
    assert_eq!(w.app.state.repo.log.len(), 10);
    w.click(600., 223.);
    assert_eq!(w.app.state.commit, Some(0));
    assert_eq!(w.app.state.files.len(), 1);
    w.screenshot("history");
    w.click(480., 198.);
    assert_eq!(w.app.state.commit, None);
    w.click_control(
        Role::Button,
        "暂存文件 Assets/Scripts/Game/PlayerInventory.cs",
    );
    assert_eq!(g.status().unwrap().staged.len(), 2);
    assert_eq!(w.app.state.repo.status.staged.len(), 2);
    assert_eq!(w.app.state.selected.as_ref().unwrap().0, Source::Index);
    w.click(40., 88.);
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
    w.click(70., 202.);
    assert!(!w.app.state.files_only);
    w.app.state.select(Some(1));
    w.frame();
    w.app.state.select(Some(3));
    w.frame();
    w.app.state.select(None);
    w.wait();
    assert_eq!(w.app.state.selected_file().unwrap().path, "README.md");
    assert_eq!(w.app.state.patch.adds, 2);
    w.screen = Offscreen::new(960., 620., 1.25).unwrap();
    w.frame();
    w.frame();
    w.screenshot("compact");
}

#[cfg(windows)]
#[test]
fn menu_bar_supports_dragging_and_window_controls() {
    let mut app = Desktop::new(None);
    let mut ctx = Context::new(theme());
    let mut target = Offscreen::new(1000., 680., 1.).unwrap();
    ctx.frame(&mut target, &mut app);
    ctx.frame(&mut target, &mut app);
    let pixels = &target.snapshot().pixels;
    for y in [0, 15, 31, 40] {
        assert_eq!(pixels[y * 1000 + 500] & 0xffffff, 0x0b489f);
    }
    let body = (MENU_HEIGHT + TAB_HEIGHT) as usize;
    assert_eq!(pixels[body * 1000 + 500] & 0xffffff, 0xffffff);
    ctx.input.pointer = Some((500., 15.));
    ctx.input.pressed = true;
    ctx.frame(&mut target, &mut app);
    ctx.input.pointer = Some((520., 15.));
    ctx.input.down = true;
    assert!(ctx.frame(&mut target, &mut app).drag_window);
    ctx.input.down = false;
    ctx.input.released = true;
    ctx.frame(&mut target, &mut app);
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

#[test]
fn file_views_are_invalidated_even_when_the_file_count_stays_the_same() {
    let mut state = State::default();
    state.editor.search = "OLD".into();
    let mut repo = Repo::default();
    Arc::get_mut(&mut repo.status).unwrap().work.push(File {
        submodule: false,
        code: 'R',
        path: "after".into(),
        old: Some("old".into()),
    });
    state.install(repo, Focus::Keep);
    let view = state.file_view(&Source::Work);
    assert_eq!(view.rows, [0]);
    assert!(std::sync::Arc::ptr_eq(
        &view,
        &state.file_view(&Source::Work)
    ));
    assert!(state.file_view(&Source::Index).rows.is_empty());
    let mut repo = Repo::default();
    Arc::get_mut(&mut repo.status).unwrap().work.push(File {
        submodule: false,
        code: 'M',
        path: "other".into(),
        old: None,
    });
    state.install(repo, Focus::Keep);
    assert!(state.file_view(&Source::Work).rows.is_empty());
    assert!(state.selected_file().is_none());
    state.editor.search = "otHeR".into();
    assert_eq!(state.file_view(&Source::Work).rows, [0]);
    state.suspend();
    assert!(state.repo.status.work.is_empty());
    assert!(state.repo.log.is_empty() && state.patch.lines.is_empty());
}

#[test]
fn large_first_search_preserves_indices_across_sort_and_filter_changes() {
    let mut state = State::default();
    Arc::get_mut(&mut state.repo.status).unwrap().work = (0..16_385)
        .map(|i| File {
            submodule: false,
            code: 'M',
            path: format!("dir/{:05}", 16_385 - i),
            old: matches!(i, 42 | 16_380).then(|| "旧名-File".into()),
        })
        .collect();
    state.editor.search = "旧名-FILE".into();
    state.editor.by_path = true;
    assert_eq!(state.file_view(&Source::Work).rows, [16_380, 42]);
    state.editor.by_path = false;
    assert_eq!(state.file_view(&Source::Work).rows, [42, 16_380]);
    state.editor.search = "dir/00001".into();
    assert_eq!(state.file_view(&Source::Work).rows, [16_384]);
    state.editor.search.clear();
    let all = state.file_view(&Source::Work);
    assert_eq!(all.rows.len(), 16_385);
    state.editor.search = "dir/0000".into();
    assert_eq!(state.file_view(&Source::Work).rows.len(), 9);
    state.editor.search = "dir/00002".into();
    assert_eq!(state.file_view(&Source::Work).rows, [16_383]);
    state.editor.search.clear();
    assert!(Arc::ptr_eq(&all, &state.file_view(&Source::Work)));
}

#[test]
fn latest_query_and_snapshot_win_while_indexing_large_lists() {
    let (_tmp, g) = fixture();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1280., 800., 1.).unwrap(),
    };
    w.wait();
    let repo = |name: &str| {
        let mut repo = Repo {
            root: g.root.clone(),
            ..Default::default()
        };
        let status = Arc::get_mut(&mut repo.status).unwrap();
        status.work = (0..20_000)
            .rev()
            .map(|i| File {
                submodule: false,
                path: format!("{name}/{i:05}"),
                code: 'U',
                old: None,
            })
            .collect();
        repo
    };
    w.app.state.editor.search = "first".into();
    w.app.state.install(repo("first"), Focus::Keep);
    w.frame();
    assert!(w.app.state.pending_views.is_some());
    w.app.state.install(repo("second"), Focus::Keep);
    w.frame();
    w.app.state.editor.search = "second/19".into();
    w.app.state.editor.by_path = true;
    w.frame();
    w.app.state.editor.search = "SECOND/19999".into();
    w.app.state.select(None);
    let start = Instant::now();
    loop {
        w.frame();
        if w.app.state.pending_views.is_none() {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(2));
    }
    w.wait();
    assert_eq!(w.app.state.selected_file().unwrap().path, "second/19999");
    assert_eq!(w.app.state.file_view(&Source::Work).rows, [0]);
    w.app.state.files = Vec::with_capacity(250_000);
    w.app.state.select(None);
    assert_eq!(w.app.state.files.capacity(), 0);
}
