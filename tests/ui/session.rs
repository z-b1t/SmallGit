use super::*;
use std::path::Path;

fn new_window(dir: &Path, open: Option<PathBuf>) -> WindowTest {
    let library = library::Library::load(Some(dir.join("recent.txt")));
    WindowTest {
        app: Desktop::with_library(open, library),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860., 1.).unwrap(),
    }
}

fn launch(dir: &Path, open: Option<PathBuf>) -> WindowTest {
    let mut w = new_window(dir, open);
    w.wait();
    w
}

fn exit(mut w: WindowTest) {
    assert!(w.app.close_requested(cpui::Window::MAIN));
}

fn titles(w: &WindowTest) -> Vec<String> {
    let top = MENU_HEIGHT as f64;
    w.ctx
        .accessibility()
        .nodes
        .iter()
        .filter(|(_, n)| {
            n.role() == Role::Label
                && n.label() != Some("切换工作区")
                && n.bounds()
                    .is_some_and(|r| r.y0 >= top && r.y1 <= top + TAB_HEIGHT as f64)
        })
        .filter_map(|(_, n)| n.value().map(str::to_owned))
        .collect()
}

#[test]
fn worktree_tabs_follow_branch_occupancy_and_remove_only_after_confirmation() {
    let (tmp, g) = fixture();
    g.read(&["commit", "--allow-empty", "-qm", "base"]).unwrap();
    let mut w = launch(&tmp.0, Some(g.root.clone()));
    w.app.state.draft = "保留主目录的草稿".into();
    w.click_control(Role::Button, "创建工作树");
    w.settle();
    w.ctx.input.text.push_str("feature/ui");
    w.frame();
    w.settle();
    w.screenshot("worktree-create");
    w.click_control(Role::Button, "创建");
    let linked = tmp.0.join("TapTap-feature-ui");
    assert_eq!(w.app.state.repo.root, linked);
    assert_eq!(w.app.state.repo.current().branch, "feature/ui");
    assert!(w.app.state.draft.is_empty());
    w.app.state.draft = "工作树草稿".into();
    w.click(230., TAB_Y);
    assert_eq!(w.app.state.draft, "保留主目录的草稿");
    w.settle();
    w.screenshot("worktree-sidebar");
    let branch = w.control_rect(Role::Label, "feature/ui", 0);
    w.ctx.input.pointer = Some((85., (branch.y0 + 5.) as f32));
    for _ in 0..2 {
        w.ctx.input.pressed = true;
        w.frame();
        w.ctx.input.released = true;
        w.frame();
    }
    w.wait();
    assert_eq!(w.app.state.repo.root, linked);
    assert_eq!(w.app.state.draft, "工作树草稿");
    assert_eq!(w.app.tabs.other.len(), 1);
    assert_eq!(g.status().unwrap().head.branch, "main");
    w.click(230., TAB_Y);
    fs::write(g.root.join(".git/info/exclude"), "*.local\n").unwrap();
    fs::write(linked.join("private.local"), "keep").unwrap();
    let remove = |w: &mut WindowTest| {
        let tree = w.control_rect(Role::Label, "feature/ui", 1);
        w.context(85., (tree.y0 + 5.) as f32);
        w.click_control(Role::MenuItem, "移除工作树…");
        w.settle();
    };
    remove(&mut w);
    w.screenshot("worktree-remove");
    w.control_rect(Role::Label, "private.local", 0);
    w.control_rect(
        Role::Label,
        "该工作树有未保存的提交说明草稿，移除后将丢失。",
        0,
    );
    w.click_control(Role::Button, "取消");
    assert!(linked.join("private.local").exists());
    assert!(w.app.tabs.has_worktree_draft(&linked));
    fs::remove_file(linked.join("private.local")).unwrap();
    remove(&mut w);
    w.click_control(Role::Button, "确认移除");
    assert!(!linked.exists());
    assert!(w.app.tabs.other.is_empty());
    assert_eq!(w.app.state.repo.worktrees.len(), 1);
    assert_eq!(
        w.app.state.repo.available_branches().next().unwrap().name,
        "feature/ui"
    );
    for file in ["workspaces.toml", "recent.txt"] {
        assert!(
            !fs::read_to_string(tmp.0.join(file))
                .unwrap()
                .contains("TapTap-feature-ui")
        );
    }
}

#[test]
fn workspaces_keep_separate_tabs_and_in_memory_drafts() {
    let (tmp, g) = fixture();
    saved_tabs(&tmp.0, &g, &["other"]);
    let mut w = launch(&tmp.0, None);
    let workspace = |w: &WindowTest, name: &str| {
        w.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("切换工作区") && n.value() == Some(name))
    };
    assert!(workspace(&w, "TapTap"));
    w.app.state.draft = "第一个仓库的草稿".into();
    w.click_control(Role::Label, "other");
    w.app.state.draft = "第二个仓库的草稿".into();
    w.click(75., TAB_Y);
    w.settle();
    w.click_control(Role::MenuItem, "新建工作区");
    assert!(!w.app.state.ready());
    assert!(workspace(&w, "未命名"));
    w.app.state.open_path(tmp.0.join("other"));
    w.wait();
    assert!(workspace(&w, "other"));
    assert!(w.app.state.draft.is_empty());
    w.click(75., TAB_Y);
    w.click_control(Role::MenuItem, "重命名当前工作区…");
    w.settle();
    w.ctx.input.keys.push(Key::SelectAll);
    w.frame();
    w.ctx.input.text.push_str("工具");
    w.frame();
    w.click_control(Role::Button, "确定");
    w.settle();
    assert!(workspace(&w, "工具"));
    assert_eq!(w.app.tabs.drafts(&w.app.state), 2);
    w.click(75., TAB_Y);
    w.settle();
    w.screenshot("workspace-menu");
    w.click_control(Role::MenuItem, "TapTap    2 个仓库");
    assert_eq!(titles(&w), ["TapTap", "other"]);
    assert_eq!(w.app.state.repo.name(), "other");
    assert_eq!(w.app.state.draft, "第二个仓库的草稿");
    finish_preloading(&mut w);
    w.click_control(Role::Label, "TapTap");
    assert_eq!(w.app.state.draft, "第一个仓库的草稿");
    let saved = fs::read_to_string(tmp.0.join("workspaces.toml")).unwrap();
    assert!(!saved.contains("草稿"));
    drop(w);

    let mut w = launch(&tmp.0, None);
    assert_eq!(w.app.state.repo.name(), "TapTap");
    assert_eq!(w.app.tabs.drafts(&w.app.state), 0);
    w.click(75., TAB_Y);
    w.click_control(Role::MenuItem, "工具    1 个仓库");
    assert_eq!(titles(&w), ["other"]);
    w.ctx.input.shortcuts.push(Shortcut::command('w'));
    w.wait();
    assert!(workspace(&w, "工具"));
    w.click(75., TAB_Y);
    w.click_control(Role::MenuItem, "删除当前工作区…");
    w.settle();
    w.click_control(Role::Button, "删除");
    w.settle();
    assert_eq!(titles(&w), ["TapTap", "other"]);
    assert!(tmp.0.join("other/.git").is_dir());
}

#[test]
fn restarting_preserves_order_selection_and_explicit_closures() {
    let (tmp, git) = fixture();
    let dir = tmp.0.join("配置");
    let mut w = launch(&dir, Some(git.root.clone()));
    for name in ["项目 二", "第三个"] {
        let path = tmp.0.join(name);
        git.read(&["init", "-q", "-b", "dev", path.to_str().unwrap()])
            .unwrap();
        w.app.state.open_path(path);
        w.wait();
    }
    w.click_control(Role::Label, "项目 二");
    w.app.state.draft = "本次会话的草稿".into();
    assert_eq!(titles(&w), ["TapTap", "项目 二", "第三个"]);
    let mut now = Instant::now();
    for (name, to) in [("TapTap", 460.), ("项目 二", 255.)] {
        let left = w.control_rect(Role::Label, name, 0).x0;
        w.ctx.input.time = Some(now);
        w.ctx.input.pointer = Some((230., TAB_Y));
        w.ctx.input.down = true;
        w.ctx.input.pressed = true;
        w.frame();
        w.ctx.input.pointer = Some((to + 180., TAB_Y));
        w.frame();
        assert!(w.control_rect(Role::Label, name, 0).x0 > left + 190.);
        let neighbor = w.control_rect(Role::Label, "第三个", 0).x0;
        for frame in 1..=5 {
            now += Duration::from_millis(40);
            w.ctx.input.time = Some(now);
            w.frame();
            if frame == 1 {
                let shift = neighbor - w.control_rect(Role::Label, "第三个", 0).x0;
                assert!(shift > 0. && shift < 204.);
                w.screenshot("tab-drag");
            }
        }
        w.ctx.input.down = false;
        w.ctx.input.released = true;
        w.wait();
        assert_eq!(w.app.state.repo.name(), "项目 二");
        assert_eq!(w.app.state.draft, "本次会话的草稿");
    }
    w.ctx.input.time = None;
    w.frame();
    assert_eq!(titles(&w), ["第三个", "项目 二", "TapTap"]);
    assert!(!w.app.close_requested(cpui::Window::MAIN));
    w.frame();
    w.click_control(Role::Button, "取消");
    assert_eq!(w.app.state.draft, "本次会话的草稿");
    assert!(!w.app.close_requested(cpui::Window::MAIN));
    w.frame();
    w.click_control(Role::Button, "仍然退出");
    drop(w);

    let mut w = launch(&dir, None);
    assert_eq!(titles(&w), ["第三个", "项目 二", "TapTap"]);
    assert_eq!(w.app.state.repo.name(), "项目 二");
    assert_eq!(w.app.state.repo.current().branch, "dev");
    assert!(w.app.state.draft.is_empty());
    w.screenshot("restored-tabs");
    w.click_control(Role::Label, "TapTap");
    assert_eq!(w.app.state.repo.current().branch, "main");
    w.ctx.input.shortcuts.push(Shortcut::command('w'));
    w.wait();
    exit(w);

    let mut w = launch(&dir, None);
    assert_eq!(titles(&w), ["第三个", "项目 二"]);
    assert_eq!(w.app.tabs.library.recent().count(), 3);
    for _ in 0..2 {
        w.ctx.input.shortcuts.push(Shortcut::command('w'));
        w.wait();
    }
    assert!(!w.app.state.ready());
    exit(w);
    let w = launch(&dir, None);
    assert!(!w.app.state.ready());
    assert_eq!(w.app.tabs.library.recent().count(), 3);
}

#[test]
fn submodule_tabs_survive_restart_until_explicitly_closed() {
    let (tmp, git) = fixture();
    let (_source, source) = fixture();
    source
        .read(&["commit", "--allow-empty", "-qm", "init"])
        .unwrap();
    let dir = tmp.0.join("配置");
    let path = "assets/子仓库";
    git.read(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "--",
        source.root.to_str().unwrap(),
        path,
    ])
    .unwrap();
    git.read(&["commit", "-qm", "添加子模块"]).unwrap();
    let root = git.root.join(path);
    assert!(root.join(".git").is_file());
    let mut w = launch(&dir, Some(git.root.clone()));
    w.click_control(Role::TreeItem, "子仓库");
    w.click_control(Role::TreeItem, "子仓库");
    assert_eq!(titles(&w), ["TapTap", "子仓库"]);
    exit(w);

    let mut w = launch(&dir, None);
    assert_eq!(titles(&w), ["TapTap", "子仓库"]);
    assert!(library::same_path(&w.app.state.repo.root, &root));
    w.screenshot("restored-submodule");
    w.click_control(Role::Label, "TapTap");
    exit(w);

    let mut w = launch(&dir, None);
    assert_eq!(titles(&w), ["TapTap", "子仓库"]);
    assert_eq!(w.app.state.repo.name(), "TapTap");
    w.click_control(Role::Label, "子仓库");
    w.ctx.input.shortcuts.push(Shortcut::command('w'));
    w.wait();
    exit(w);
    let mut w = launch(&dir, None);
    assert_eq!(titles(&w), ["TapTap"]);
    w.app.state.open_path(root);
    w.frame();
    assert!(!w.app.close_requested(cpui::Window::MAIN));
    w.wait();
    exit(w);
    assert_eq!(titles(&launch(&dir, None)), ["TapTap", "子仓库"]);
}

#[test]
fn session_skips_unavailable_paths_and_honors_startup_directory() {
    let (tmp, git) = fixture();
    let other = tmp.0.join("other");
    git.read(&["init", "-q", "-b", "dev", other.to_str().unwrap()])
        .unwrap();
    let child = other.join("src");
    fs::create_dir(&child).unwrap();
    let broken = tmp.0.join("broken");
    fs::create_dir_all(broken.join(".git")).unwrap();
    let file = tmp.0.join("tabs.txt");
    let records = format!(
        "0\n{}\n{}\n{}\n{}\n{}\n",
        broken.display(),
        tmp.0.join("missing").display(),
        git.root.display(),
        git.root.display(),
        other.display()
    );
    fs::write(&file, &records).unwrap();
    let mut early =
        Desktop::with_library(None, library::Library::load(Some(tmp.0.join("recent.txt"))));
    assert!(early.close_requested(cpui::Window::MAIN));
    assert_eq!(fs::read_to_string(&file).unwrap(), records);

    let w = launch(&tmp.0, None);
    assert_eq!(titles(&w), ["TapTap", "other"]);
    assert_eq!(w.app.state.repo.name(), "TapTap");
    exit(w);
    let w = launch(&tmp.0, Some(child));
    assert_eq!(titles(&w), ["TapTap", "other"]);
    assert_eq!(w.app.state.repo.current().branch, "dev");
    exit(w);
    let w = launch(&tmp.0, None);
    assert_eq!(w.app.state.repo.name(), "other");
}

#[test]
fn reopening_a_suspended_tab_restores_the_filtered_commit_and_file() {
    let (tmp, git) = fixture();
    fs::create_dir(git.root.join("src")).unwrap();
    for name in ["a", "b"] {
        fs::write(git.root.join(name), name).unwrap();
    }
    git.read(&["add", "."]).unwrap();
    git.read(&["commit", "-qm", "sample"]).unwrap();
    let mut w = launch(&tmp.0, Some(git.root.clone()));
    w.app.state.scope_ref(Some("refs/heads/main".into()));
    w.wait();
    w.app
        .state
        .filter
        .selected_authors
        .insert("示例用户 A".into());
    w.app.state.reindex();
    w.app.state.draft = "保存草稿".into();
    let src = w.app.state.history_source().unwrap();
    w.app.state.choose(src, 1);
    w.wait();
    let scope = w.app.state.repo.scope.clone();
    // Exceed the warm-tab limit, forcing selection recovery by commit and path.
    let large = format!("@@ -0,0 +1,5000 @@\n{}", "+large\n".repeat(5000));
    w.app.state.patch = Patch::parse(large.as_bytes());
    let other = tmp.0.join("other");
    git.read(&["init", "-q", "-b", "dev", other.to_str().unwrap()])
        .unwrap();
    w.app.state.open_path(other);
    w.wait();
    w.app.state.open_path(git.root.join("src"));
    w.wait();
    assert_eq!(titles(&w), ["TapTap", "other"]);
    assert_eq!(w.app.state.repo.scope, scope);
    assert!(w.app.state.filter.selected_authors.contains("示例用户 A"));
    assert_eq!(w.app.state.draft, "保存草稿");
    assert_eq!(w.app.state.commit, Some(0));
    assert_eq!(w.app.state.selected_file().unwrap().path, "b");
    assert_eq!(w.app.state.patch.adds, 1);
}

#[test]
fn clearing_a_preview_in_a_clean_repo_ignores_late_results() {
    let (tmp, git) = fixture();
    fs::write(git.root.join("file"), "content").unwrap();
    git.read(&["add", "."]).unwrap();
    git.read(&["commit", "-qm", "initial"]).unwrap();
    let mut w = launch(&tmp.0, Some(git.root.clone()));
    w.app.state.select(Some(0));
    w.frame();
    w.app.state.select(None);
    w.wait();
    w.settle();
    assert!(w.app.state.commit.is_none() && w.app.state.selected.is_none());
    assert!(w.app.state.files.is_empty() && w.app.state.patch.lines.is_empty());
    assert!(w.app.state.error.is_empty());
}

fn begin_switch(w: &mut WindowTest, name: &str) {
    let rect = w.control_rect(Role::Label, name, 0);
    w.ctx.input.pointer = Some((
        (rect.x0 + rect.x1) as f32 / 2.,
        (rect.y0 + rect.y1) as f32 / 2.,
    ));
    w.ctx.input.pressed = true;
    w.frame();
    w.ctx.input.released = true;
    w.frame();
    // The click is handled after layout. Inspect the very next painted frame.
    w.frame();
}

fn has_label(w: &WindowTest, text: &str) -> bool {
    w.ctx
        .accessibility()
        .nodes
        .iter()
        .any(|(_, n)| n.role() == Role::Label && n.value() == Some(text))
}

#[test]
fn switching_tabs_keeps_the_workspace_and_diff_visible() {
    let (tmp, g) = fixture();
    fs::write(g.root.join("one.txt"), "first\n").unwrap();
    g.read(&["add", "."]).unwrap();
    g.read(&["commit", "-qm", "first-commit"]).unwrap();
    fs::write(g.root.join("one.txt"), "changed\n").unwrap();
    let other = tmp.0.join("other");
    g.read(&["init", "-q", "-b", "dev", other.to_str().unwrap()])
        .unwrap();
    fs::write(other.join("two.txt"), "second\n").unwrap();
    let mut w = launch(&tmp.0, Some(g.root.clone()));
    w.app.state.open_path(other);
    w.wait();
    fs::write(g.root.join("one.txt"), "new\ncontent\n").unwrap();
    let mut blank = 0;
    let mut missing_diff = 0;
    let mut slow_first = 0;
    for round in 0..6 {
        let (name, file) = if round % 2 == 0 {
            ("TapTap", "one.txt")
        } else {
            ("other", "two.txt")
        };
        let start = Instant::now();
        begin_switch(&mut w, name);
        let mut frames = 0;
        let mut first = None;
        loop {
            frames += 1;
            if !has_label(&w, "工作区") {
                blank += 1;
            }
            if w.app.state.patch.lines.is_empty() {
                missing_diff += 1;
            }
            if has_label(&w, file) && first.is_none() {
                first = Some(start.elapsed());
                if frames != 1 {
                    slow_first += 1;
                }
            }
            if round == 0 && frames == 1 {
                w.screenshot("tab-switch-first-frame");
            }
            if !w.app.state.busy() {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(15));
            std::thread::sleep(Duration::from_millis(8));
            w.frame();
        }
        println!(
            "SWITCH {round} frames={frames} first_ms={:.2} ready_ms={:.2}",
            first.unwrap().as_secs_f64() * 1000.,
            start.elapsed().as_secs_f64() * 1000.
        );
        assert_eq!(w.app.state.repo.name(), name);
        assert_eq!(w.app.state.patch.adds, if round % 2 == 0 { 2 } else { 1 });
        assert!(w.app.state.error.is_empty());
    }
    println!("SWITCH_RESULT blank={blank} missing_diff={missing_diff} delayed={slow_first}");
    assert_eq!((blank, missing_diff, slow_first), (0, 0, 0));
}

#[test]
fn first_switch_after_restart_and_rapid_clicks_never_blank_the_workspace() {
    let (tmp, g) = fixture();
    let mut w = launch(&tmp.0, Some(g.root.clone()));
    for name in ["second", "third"] {
        let root = tmp.0.join(name);
        g.read(&["init", "-q", "-b", name, root.to_str().unwrap()])
            .unwrap();
        w.app.state.open_path(root);
        w.wait();
    }
    exit(w);
    let mut w = launch(&tmp.0, None);
    assert_eq!(w.app.state.repo.name(), "third");
    begin_switch(&mut w, "second");
    assert!(has_label(&w, "工作区"));
    assert!(has_label(&w, "暂无提交记录"));
    assert!(!has_label(&w, "工作区干净"));
    assert!(!has_label(&w, "未提交的更改"));
    w.screenshot("tab-switch-restored");
    begin_switch(&mut w, "TapTap");
    assert!(has_label(&w, "工作区"));
    w.wait();
    assert_eq!(w.app.state.repo.name(), "TapTap");
    assert_eq!(w.app.state.repo.current().branch, "main");
    begin_switch(&mut w, "third");
    assert_eq!(w.app.state.repo.name(), "third");
    begin_switch(&mut w, "TapTap");
    assert_eq!(w.app.state.repo.name(), "TapTap");
    w.wait();
    w.settle();
    assert_eq!(w.app.state.repo.name(), "TapTap");
    assert_eq!(titles(&w), ["TapTap", "second", "third"]);
    w.ctx.input.shortcuts.push(Shortcut::command('w'));
    w.frame();
    w.app.tabs.save(&w.app.state).unwrap();
    let saved = fs::read_to_string(tmp.0.join("workspaces.toml")).unwrap();
    let saved: toml::Value = toml::from_str(&saved).unwrap();
    let roots = saved["items"][0]["roots"].as_array().unwrap();
    assert_eq!(roots.len(), 2);
    assert_eq!(Path::new(roots[0].as_str().unwrap()), tmp.0.join("second"));
    w.frame();
    assert!(has_label(&w, "工作区"));
    w.wait();
    assert_eq!(titles(&w), ["second", "third"]);
    assert_eq!(w.app.state.repo.name(), "second");
}

fn saved_tabs(dir: &Path, g: &Git, names: &[&str]) {
    let mut records = format!("0\n{}\n", g.root.display());
    for name in names {
        let path = dir.join(name);
        g.read(&["init", "-q", "-b", "main", path.to_str().unwrap()])
            .unwrap();
        fs::write(path.join(format!("{name}.txt")), "first\n").unwrap();
        records.push_str(&format!("{}\n", path.display()));
    }
    fs::write(dir.join("tabs.txt"), records).unwrap();
}

#[test]
fn tab_colors_follow_the_right_clicked_repository_across_restarts() {
    let (tmp, g) = fixture();
    saved_tabs(&tmp.0, &g, &["second"]);
    let second = tmp.0.join("second");
    let mut w = launch(&tmp.0, None);
    w.context(435., TAB_Y);
    w.click_control(Role::MenuItem, "紫色");
    assert_eq!(w.app.state.repo.name(), "TapTap");
    assert_eq!(w.app.tabs.library.tab_color(&g.root), None);
    let purple = w.app.tabs.library.tab_color(&second).unwrap();
    w.context(230., TAB_Y);
    w.click_control(Role::MenuItem, "绿色");
    let green = w.app.tabs.library.tab_color(&g.root).unwrap();
    assert_ne!(green, purple);
    exit(w);

    let mut w = launch(&tmp.0, None);
    assert_eq!(w.app.tabs.library.tab_color(&g.root), Some(green));
    assert_eq!(w.app.tabs.library.tab_color(&second), Some(purple));
    w.context(435., TAB_Y);
    w.screenshot("tab-colors");
    w.click_control(Role::MenuItem, "恢复默认颜色");
    assert_eq!(w.app.tabs.library.tab_color(&second), None);
    assert_eq!(w.app.tabs.library.tab_color(&g.root), Some(green));
}

#[test]
fn dragging_the_active_tab_left_keeps_the_visible_range() {
    let (tmp, g) = fixture();
    saved_tabs(&tmp.0, &g, &["one", "two", "three", "four", "five", "six"]);
    let mut w = launch(&tmp.0, Some(tmp.0.join("six")));
    w.screen = Offscreen::new(1140., 620., 1.).unwrap();
    w.wait();
    assert_eq!(titles(&w), ["one", "two", "three", "four", "five", "six"]);
    let first = w.control_rect(Role::Label, "one", 0);
    let start = w.control_rect(Role::Label, "six", 0);
    let right = start.x0 as f32 + 5.;
    w.ctx.input.pointer = Some((right, TAB_Y));
    w.ctx.input.pressed = true;
    w.ctx.input.down = true;
    w.frame();
    let now = Instant::now();
    w.ctx.input.time = Some(now);
    w.ctx.input.pointer = Some((right, 220.));
    w.frame();
    assert_eq!(w.control_rect(Role::Label, "six", 0), start);
    w.ctx.input.pointer = Some((50., 260.));
    w.frame();
    let moved = w.control_rect(Role::Label, "six", 0);
    assert_eq!(moved.x0, first.x0);
    assert_eq!(moved.y0, start.y0);
    w.ctx.input.time = Some(now + Duration::from_millis(60));
    w.frame();
    assert!(w.control_rect(Role::Label, "one", 0).x0 > first.x0 + 60.);
    w.screenshot("tab-outside-strip");
    w.ctx.input.down = false;
    w.ctx.input.released = true;
    w.frame();
    for frame in 1..=7 {
        w.ctx.input.time = Some(now + Duration::from_millis(60 + frame * 40));
        w.frame();
    }
    assert_eq!(titles(&w), ["six", "one", "two", "three", "four", "five"]);
    assert_eq!(w.app.state.repo.name(), "six");

    w.ctx.input.pointer = Some((first.x0 as f32 + 5., TAB_Y));
    w.ctx.input.pressed = true;
    w.ctx.input.down = true;
    w.frame();
    w.ctx.input.pointer = Some((right, 15.));
    w.frame();
    let moved = w.control_rect(Role::Label, "six", 0);
    assert!((moved.x0 - start.x0).abs() < 1.);
    assert_eq!(moved.y0, start.y0);
    w.ctx.input.keys.push(Key::Escape);
    w.frame();
    w.ctx.input.down = false;
    w.ctx.input.released = true;
    w.wait();
    w.app.tabs.save(&w.app.state).unwrap();
    let saved = fs::read_to_string(tmp.0.join("workspaces.toml")).unwrap();
    let saved: toml::Value = toml::from_str(&saved).unwrap();
    let roots = saved["items"][0]["roots"].as_array().unwrap();
    assert_eq!(Path::new(roots[1].as_str().unwrap()), tmp.0.join("six"));
}

fn finish_preloading(w: &mut WindowTest) {
    let start = Instant::now();
    while w.app.tabs.preload_status().0 {
        assert!(start.elapsed() < Duration::from_secs(20));
        assert!(!w.app.state.busy());
        assert!(w.app.state.error.is_empty());
        std::thread::sleep(Duration::from_millis(8));
        w.frame();
    }
}

#[test]
fn startup_warms_first_visits_without_blocking_or_displacing_other_tabs() {
    let (tmp, g) = fixture();
    let names = ["one", "two", "three", "four", "five"];
    saved_tabs(&tmp.0, &g, &names);
    let mut w = new_window(&tmp.0, None);
    let start = Instant::now();
    loop {
        w.frame();
        assert_eq!(w.app.tabs.preload_status().1, None);
        if !w.app.state.busy() {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(8));
    }
    assert!(has_label(&w, "工作区"));
    assert!(w.app.tabs.preload_status().0);
    w.app.state.draft = "正在编辑".into();
    finish_preloading(&mut w);
    assert_eq!(w.app.state.repo.name(), "TapTap");
    assert_eq!(w.app.state.draft, "正在编辑");
    assert_eq!(w.app.tabs.library.recent().count(), 1);
    assert_eq!(
        titles(&w),
        ["TapTap", "one", "two", "three", "four", "five"]
    );

    // The cached diff should appear immediately and then pick up external edits.
    fs::write(tmp.0.join("one/one.txt"), "line1\nline2\n").unwrap();
    for name in names {
        begin_switch(&mut w, name);
        assert_eq!(w.app.state.repo.name(), name);
        assert!(has_label(&w, &format!("{name}.txt")));
        assert_eq!(w.app.state.patch.adds, 1);
        w.wait();
        assert_eq!(w.app.state.patch.adds, if name == "one" { 2 } else { 1 });
    }
}

#[test]
fn activating_a_loading_tab_takes_over_the_worker_and_skips_failed_preloads() {
    let (tmp, g) = fixture();
    saved_tabs(&tmp.0, &g, &["near", "broken", "far"]);
    fs::write(tmp.0.join("broken/.git/HEAD"), "invalid").unwrap();
    let mut w = launch(&tmp.0, None);
    let start = Instant::now();
    while w.app.tabs.preload_status().1.is_none() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(8));
        w.frame();
    }
    assert_eq!(
        w.app.tabs.preload_status().1,
        Some(tmp.0.join("near").as_path())
    );
    begin_switch(&mut w, "near");
    assert!(has_label(&w, "工作区"));
    assert_ne!(
        w.app.tabs.preload_status().1,
        Some(tmp.0.join("near").as_path())
    );
    w.wait();
    assert_eq!(w.app.state.repo.name(), "near");
    assert_eq!(w.app.state.patch.adds, 1);
    finish_preloading(&mut w);
    assert_eq!(w.app.state.repo.name(), "near");
    assert!(w.app.state.error.is_empty());
    begin_switch(&mut w, "far");
    assert!(has_label(&w, "far.txt"));
    assert_eq!(w.app.state.patch.adds, 1);
    w.wait();
}
