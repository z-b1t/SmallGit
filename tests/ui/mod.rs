mod commit;
mod conflict;
mod dialogs;
mod hunks;
mod library_panel;
mod progress;
mod repositories;
mod session;
mod settings;
mod workspace;

use super::*;
use cpui::accesskit::Role;
use cpui::{Context, Offscreen};
use std::{
    fs,
    process::Command,
    time::{Duration, Instant},
};
fn theme() -> Theme {
    colors::theme(false)
}

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn fixture() -> (Fixture, Git) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "smallgit-ui-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&path).unwrap();
    #[cfg(target_os = "macos")]
    let path = path.canonicalize().unwrap();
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
        ("user.name", "示例用户 A"),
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
    git.read(&["config", "user.name", "示例用户 B"]).unwrap();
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
    git.read(&["config", "user.name", "示例用户 A"]).unwrap();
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
const TAB_Y: f32 = MENU_HEIGHT as f32 + TAB_HEIGHT as f32 / 2.;
const TOOLBAR_TOP: u32 = MENU_HEIGHT + TAB_HEIGHT;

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
    fn context(&mut self, x: f32, y: f32) {
        self.ctx.input.pointer = Some((x, y));
        self.frame();
        self.ctx.input.secondary = true;
        self.frame();
        self.settle();
    }
    fn click_control(&mut self, role: Role, label: &str) {
        self.click_nth(role, label, 0);
    }
    fn control_rect(&self, role: Role, label: &str, index: usize) -> cpui::accesskit::Rect {
        let tree = self.ctx.accessibility();
        tree.nodes
            .iter()
            .map(|(_, node)| node)
            .filter(|node| node.role() == role && node.label().or(node.value()) == Some(label))
            .nth(index)
            .and_then(|node| node.bounds())
            .unwrap_or_else(|| {
                panic!(
                    "missing {role:?} {label}: {:?}",
                    tree.nodes
                        .iter()
                        .map(|(_, n)| (n.role(), n.label()))
                        .collect::<Vec<_>>()
                )
            })
    }
    fn click_nth(&mut self, role: Role, label: &str, index: usize) {
        let rect = self.control_rect(role, label, index);
        self.click(
            ((rect.x0 + rect.x1) * 0.5) as f32,
            ((rect.y0 + rect.y1) * 0.5) as f32,
        );
    }
    fn settle(&mut self) {
        std::thread::sleep(Duration::from_millis(200));
        self.frame();
        self.frame();
    }
    fn escape(&mut self) {
        self.ctx.input.keys.push(Key::Escape);
        self.frame();
        self.settle();
    }
    fn screenshot(&self, name: &str) {
        if std::env::var_os("SMALLGIT_SCREENSHOTS").is_none() {
            return;
        }
        let shot = self.screen.snapshot();
        let folder =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-artifacts/screenshots");
        fs::create_dir_all(&folder).unwrap();
        let file = fs::File::create(folder.join(format!("{name}.png"))).unwrap();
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

impl WindowTest {
    fn press_add(&mut self) -> cpui::Id {
        self.ctx.input.pointer = Some((360., TAB_Y));
        self.ctx.input.pressed = true;
        self.frame();
        self.ctx.input.released = true;
        let output = self.ctx.frame(&mut self.screen, &mut self.app);
        let (key, dialog) = output.file_dialog.expect("标签栏加号应请求选择文件夹");
        assert_eq!(dialog.kind, cpui::FileDialogKind::OpenFolder);
        key
    }
}
