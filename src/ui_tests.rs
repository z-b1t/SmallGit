use super::*;
use cpui::{Context, Offscreen};
use std::{
    fs,
    process::Command,
    time::{Duration, Instant},
};
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn fixture() -> (Fixture, Git) {
    let path = std::env::temp_dir().join(format!("gittools-ui-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let tmp = Fixture(path.clone());
    let root = path.join("TapTap");
    fs::create_dir(&root).unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q", "-b", "main"])
            .current_dir(&root)
            .status()
            .unwrap()
            .success()
    );
    let git = Git::new(root);
    for (key, value) in [
        ("user.name", "林舟"),
        ("user.email", "ui@example.invalid"),
        ("core.hooksPath", "disabled-hooks"),
        ("core.autocrlf", "false"),
        ("commit.gpgsign", "false"),
    ] {
        git.read(&["config", key, value]).unwrap();
    }
    (tmp, git)
}
fn prepare(git: &Git) {
    let change = |path: &str, data: &str, msg: &str| {
        fs::write(git.root.join(path), data).unwrap();
        git.read(&["add", "--", path]).unwrap();
        git.read(&["commit", "-qm", msg]).unwrap();
    };
    fs::create_dir_all(git.root.join("Assets/Scripts/Game")).unwrap();
    change("README.md", "# TapTap\n", "创建游戏项目");
    change(
        "Assets/Scripts/Game/Game.cs",
        "class Game {}\n",
        "添加场景管理器",
    );
    change("Assets/Config.json", "{}\n", "添加基础配置");
    change("README.md", "# TapTap\n## Run\n", "补充开发环境说明");
    change(
        "Assets/Config.json",
        "{\n  \"fps\": 60\n}\n",
        "设置游戏目标帧率",
    );
    git.read(&["tag", "v0.8.0"]).unwrap();
    git.read(&["switch", "-c", "feature/inventory"]).unwrap();
    git.read(&["config", "user.name", "陈旭"]).unwrap();
    change(
        "Assets/Scripts/Game/Inventory.cs",
        "class Inventory {}\n",
        "实现道具与背包管理",
    );
    change(
        "Assets/Scripts/Game/Inventory.cs",
        "class Inventory {\n    public int Capacity = 24;\n}\n",
        "调整物品栏容量与默认格数",
    );
    git.read(&["switch", "main"]).unwrap();
    git.read(&["config", "user.name", "林舟"]).unwrap();
    change(
        "Assets/Scripts/Game/SaveManager.cs",
        "class SaveManager {}\n",
        "添加游戏存档与自动保存",
    );
    git.read(&[
        "merge",
        "-q",
        "--no-ff",
        "-m",
        "合并分支 feature/inventory",
        "feature/inventory",
    ])
    .unwrap();
    change(
        "Assets/Scripts/Game/PlayerInventory.cs",
        "public class PlayerInventory\n{\n    private void Update()\n    {\n        if (Input.GetKeyDown(KeyCode.Z))\n        {\n            GrantDebugSupplies();\n        }\n        NearbyPickup = FindNearestCollectable();\n    }\n}\n",
        "优化背包物品的堆叠逻辑",
    );
    git.read(&["update-ref", "refs/remotes/origin/main", "HEAD"])
        .unwrap();
    fs::write(git.root.join("Assets/Scripts/Game/PlayerInventory.cs"),"public class PlayerInventory\n{\n    private void Update()\n    {\n        if (!player.CanInteract) return;\n        if (Input.GetKeyDown(interactKey))\n            TryPickup();\n        NearbyPickup = FindNearestCollectable();\n    }\n}\n").unwrap();
    fs::write(
        git.root.join("Assets/Scripts/Game/SaveManager.cs"),
        "class SaveManager {\n    private bool dirty;\n}\n",
    )
    .unwrap();
    git.read(&["add", "--", "Assets/Scripts/Game/SaveManager.cs"])
        .unwrap();
    fs::write(
        git.root.join("README.md"),
        "# TapTap\n## Run\n\nOpen Unity Hub\n",
    )
    .unwrap();
    fs::write(git.root.join("说明.txt"), "中文测试\n").unwrap();
}
struct WindowTest {
    app: Desktop,
    ctx: Context,
    screen: Offscreen,
}
impl WindowTest {
    fn frame(&mut self) {
        self.ctx.frame(&mut self.screen, &mut self.app);
    }
    fn wait(&mut self) {
        let start = Instant::now();
        self.frame();
        while self.app.state.busy() {
            assert!(start.elapsed() < Duration::from_secs(30), "timed out");
            std::thread::sleep(Duration::from_millis(15));
            self.frame();
        }
        self.frame();
        self.frame();
        assert!(self.app.state.error.is_empty(), "{}", self.app.state.error);
    }
    fn click(&mut self, x: f32, y: f32) {
        self.ctx.input.pointer = Some((x, y));
        self.ctx.input.pressed = true;
        self.frame();
        self.ctx.input.released = true;
        self.frame();
        self.wait();
    }
    fn screenshot(&self, name: &str) {
        if std::env::var_os("GITTOOLS_SCREENSHOTS").is_none() {
            return;
        }
        let shot = self.screen.snapshot();
        let file = fs::File::create(format!("target/{name}.png")).unwrap();
        let mut output = png::Encoder::new(file, shot.width, shot.height);
        output.set_color(png::ColorType::Rgb);
        output.set_depth(png::BitDepth::Eight);
        let mut enc = output.write_header().unwrap();
        let rgb: Vec<_> = shot
            .pixels
            .iter()
            .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
            .collect();
        enc.write_image_data(&rgb).unwrap();
    }
}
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
    w.click(891., 559. + caption / 2.);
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
