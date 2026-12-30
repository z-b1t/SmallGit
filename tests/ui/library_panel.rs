use super::*;

#[test]
fn imports_legacy_data_once_without_overwriting_either_profile() {
    let base = tempfile::tempdir().unwrap();
    let dir = base.path().join("SmallGit");
    let legacy = base.path().join("GitTools");
    assert_eq!(library::data_dir(base.path()), dir);

    fs::create_dir(&legacy).unwrap();
    let files = ["recent.txt", "settings.toml", "tabs.txt"];
    for name in files {
        fs::write(legacy.join(name), name).unwrap();
    }
    fs::write(legacy.join("unrelated.txt"), "ignored").unwrap();
    assert_eq!(library::data_dir(base.path()), dir);
    for name in files {
        assert_eq!(fs::read_to_string(dir.join(name)).unwrap(), name);
    }
    assert!(!dir.join("unrelated.txt").exists());

    fs::write(dir.join("tabs.txt"), "").unwrap();
    assert_eq!(library::data_dir(base.path()), dir);
    assert_eq!(fs::read_to_string(dir.join("tabs.txt")).unwrap(), "");
    assert_eq!(
        fs::read_to_string(legacy.join("tabs.txt")).unwrap(),
        "tabs.txt"
    );
}

fn window(root: Option<PathBuf>) -> WindowTest {
    let mut w = WindowTest {
        app: Desktop::new(root),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860., 1.).unwrap(),
    };
    w.wait();
    w
}

#[test]
fn quick_open_selects_existing_tab_and_reopens_closed_project() {
    let (tmp, g) = fixture();
    prepare(&g);
    let clone = tmp.0.join("游戏项目");
    g.read(&["clone", "--", ".", clone.to_str().unwrap()])
        .unwrap();
    let mut w = window(Some(g.root.clone()));
    w.app.state.draft = "原始草稿".into();
    w.app.state.open_path(clone.clone());
    w.wait();
    assert_eq!(w.app.tabs.library.recent().count(), 2);
    w.click_control(Role::Button, "快速打开仓库");
    w.settle();
    w.screenshot("library");
    assert!(w.app.tabs.library.visible);
    w.ctx.input.text.push_str("tApTaP");
    w.frame();
    w.ctx.input.keys.push(Key::Enter);
    w.wait();
    assert!(!w.app.tabs.library.visible);
    assert_eq!(w.app.state.draft, "原始草稿");
    assert_eq!(w.app.state.repo.name(), "TapTap");
    w.click(533., 46.);
    assert_eq!(w.app.tabs.library.recent().count(), 2);
    w.ctx.input.shortcuts.push(Shortcut::command('p'));
    w.wait();
    w.settle();
    w.ctx.input.text.push_str("游项");
    w.settle();
    w.screenshot("quick-open");
    w.ctx.input.keys.push(Key::Enter);
    w.wait();
    assert_eq!(w.app.state.repo.name(), "游戏项目");
    assert!(w.app.state.draft.is_empty());
    assert!(!w.app.tabs.library.visible);
    w.click_control(Role::Button, "本地仓库");
    w.settle();
    w.click_control(Role::Button, "固定仓库面板");
    w.settle();
    assert!(w.app.tabs.library.docked(1400.));
    w.screenshot("library-pinned");
    w.ctx.input.shortcuts.push(Shortcut::command('p'));
    w.settle();
    w.ctx.input.text.push_str("tPt");
    w.frame();
    w.ctx.input.keys.push(Key::Enter);
    w.wait();
    assert_eq!(w.app.state.draft, "原始草稿");
    assert_eq!(w.app.tabs.other.len(), 1);
    assert!(w.app.tabs.library.docked(1400.));
    w.click_control(Role::Button, "取消固定");
    w.escape();
    assert!(!w.app.tabs.library.visible);
}

#[test]
fn quick_open_persists_more_than_eight_and_distinguishes_paths() {
    let (tmp, g) = fixture();
    let dir = tmp.0.join("第二个目录");
    fs::create_dir_all(&dir).unwrap();
    let other = dir.join("TapTap");
    g.read(&["init", "-q", "-b", "dev", other.to_str().unwrap()])
        .unwrap();
    let storage = tmp.0.join("SmallGit/recent.txt");
    let mut lib = library::Library::load(Some(storage.clone()));
    for i in 0..10 {
        lib.remember(&Repo {
            root: tmp.0.join(format!("旧项目{i}")),
            ..Default::default()
        });
    }
    lib.remember(&g.load(Scope::default()).unwrap());
    lib.remember(&Git::new(other.clone()).load(Scope::default()).unwrap());
    lib.remember(&g.load(Scope::default()).unwrap());
    let mut w = window(None);
    w.app.tabs.library = library::Library::load(Some(storage));
    assert_eq!(w.app.tabs.library.recent().count(), 12);
    w.frame();
    w.ctx.input.shortcuts.push(Shortcut::command('p'));
    w.settle();
    w.ctx.input.text.push_str("无匹配");
    w.frame();
    w.ctx.input.keys.push(Key::Enter);
    w.wait();
    assert!(!w.app.state.ready());
    w.escape();
    w.ctx.input.shortcuts.push(Shortcut::command('p'));
    w.settle();
    w.ctx.input.text.push_str("二目/Tp");
    w.settle();
    w.click(700., 228.);
    assert_eq!(w.app.state.repo.current().branch, "dev");
    w.ctx.input.shortcuts.push(Shortcut::command('p'));
    w.settle();
    w.ctx.input.text.push_str("ttp");
    w.frame();
    w.ctx.input.keys.push(Key::Down);
    w.frame();
    w.ctx.input.keys.push(Key::Enter);
    w.wait();
    assert_eq!(w.app.state.repo.current().branch, "main");
    w.click_control(Role::Button, "本地仓库");
    w.settle();
    w.ctx.input.text.push_str("第二个目录");
    w.settle();
    w.ctx.input.keys.push(Key::Enter);
    w.wait();
    assert_eq!(
        w.app.state.repo.root.canonicalize().unwrap(),
        other.canonicalize().unwrap()
    );
    assert_eq!(w.app.state.repo.current().branch, "dev");
    assert_eq!(w.app.tabs.library.recent().count(), 12);
}

#[test]
fn removing_a_closed_project_keeps_the_repository() {
    let (tmp, g) = fixture();
    let storage = tmp.0.join("projects.txt");
    fs::write(&storage, format!("{}\n", g.root.display())).unwrap();
    let mut w = window(None);
    w.app.tabs.library = library::Library::load(Some(storage.clone()));
    w.frame();
    w.click_control(Role::Button, "本地仓库");
    w.settle();
    w.context(1200., 142. + TAB_HEIGHT as f32);
    w.click_control(Role::MenuItem, "从列表移除");
    assert!(w.app.tabs.library.is_empty());
    assert!(library::Library::load(Some(storage)).is_empty());
    assert!(g.root.join(".git").is_dir());
}
