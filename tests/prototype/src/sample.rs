//! 只用于检查界面与联动。所有文件、提交、分支都来自这里。
pub struct History {
    pub id: &'static str,
    pub time: &'static str,
    pub author: &'static str,
    pub subject: &'static str,
    pub path: &'static str,
    pub diff: &'static str,
}

macro_rules! entry {
    ($id:literal, $time:literal, $author:literal, $subject:literal, $file:literal, $diff:literal) => {
        History {
            id: $id,
            time: $time,
            author: $author,
            subject: $subject,
            path: $file,
            diff: $diff,
        }
    };
}

pub const LOG: &[History] = &[
    entry!("", "", "", "未提交的更改", "", ""),
    entry!(
        "76fad0c",
        "12-26 12:38",
        "示例用户 A",
        "优化背包物品的堆叠逻辑",
        "Assets/Scripts/Game/ItemStack.cs",
        "-return count + amount;\n+return Math.Min(count + amount, limit);"
    ),
    entry!(
        "387158b",
        "12-26 11:06",
        "示例用户 A",
        "合并分支 feature/inventory",
        "Assets/Scripts/Game/Inventory.cs",
        "-public int Capacity = 12;\n+public int Capacity = 24;"
    ),
    entry!(
        "de7f4dc",
        "12-26 10:49",
        "示例用户 B",
        "调整物品栏容量与默认格数",
        "Assets/Scripts/Game/Inventory.cs",
        "-public int Capacity = 12;\n+public int Capacity = 24;"
    ),
    entry!(
        "9c863f0",
        "12-26 09:54",
        "示例用户 B",
        "添加道具拾取音效",
        "Assets/Scripts/Audio/Sound.cs",
        "+audio.Play(pickupClip);"
    ),
    entry!(
        "b477dc4",
        "12-25 20:42",
        "示例用户 A",
        "修复读取存档后角色位置偏移的问题",
        "Assets/Scripts/Game/Player.cs",
        "-transform.position += spawn;\n+transform.position = spawn;"
    ),
    entry!(
        "c9101f9",
        "12-25 20:11",
        "示例用户 B",
        "更新物品图标的导入配置",
        "Assets/Art/Items.png.meta",
        "-  filterMode: 1\n+  filterMode: 0"
    ),
    entry!(
        "912c8dd",
        "12-25 19:52",
        "示例用户 A",
        "添加游戏存档与自动保存",
        "Assets/Scripts/Game/SaveManager.cs",
        "+void OnApplicationQuit()\n+{\n+    Save();\n+}"
    ),
    entry!(
        "e46e5e3",
        "12-25 18:24",
        "示例用户 A",
        "更新测试版本号",
        "ProjectSettings/ProjectSettings.asset",
        "-  bundleVersion: 0.7.1\n+  bundleVersion: 0.8.0"
    ),
    entry!(
        "300c54e",
        "12-25 17:58",
        "示例用户 C",
        "合并分支 fix/camera",
        "Assets/Scripts/Camera/Follow.cs",
        "-target = player.position;\n+target = player.position + offset;"
    ),
    entry!(
        "6ee0301",
        "12-25 16:37",
        "示例用户 C",
        "修正相机跟随时的垂直偏移",
        "Assets/Scripts/Camera/Follow.cs",
        "-target = player.position;\n+target = player.position + offset;"
    ),
    entry!(
        "67b7906",
        "12-25 16:15",
        "示例用户 C",
        "限制镜头缩放范围",
        "Assets/Scripts/Camera/Zoom.cs",
        "-size += input;\n+size = Mathf.Clamp(size + input, 2f, 8f);"
    ),
    entry!(
        "c4f4743",
        "12-25 15:48",
        "示例用户 A",
        "整理场景资源目录",
        "Assets/Scenes/Game.unity",
        "-  m_Name: Scene\n+  m_Name: Game"
    ),
    entry!(
        "4c5a9b7",
        "12-25 15:10",
        "示例用户 B",
        "调整角色初始移动速度",
        "Assets/Scripts/Game/Player.cs",
        "-speed = 3f;\n+speed = 4f;"
    ),
    entry!(
        "00d19fc",
        "12-25 14:32",
        "示例用户 A",
        "增加关卡切换时的淡入效果",
        "Assets/Scripts/UI/ScenePanel.cs",
        "+panel.FadeIn(0.2f);"
    ),
    entry!(
        "9c3e5a9",
        "12-25 13:12",
        "示例用户 B",
        "补充开发环境说明",
        "README.md",
        "+## 本地开发\n+使用 Unity Hub 打开项目。"
    ),
    entry!(
        "253008e",
        "12-25 11:56",
        "示例用户 A",
        "配置键盘与手柄输入映射",
        "Assets/Scripts/Input.cs",
        "+jump = input.GetButtonDown(\"Jump\");"
    ),
    entry!(
        "1bb1b8a",
        "12-25 10:35",
        "示例用户 A",
        "初始化游戏场景",
        "Assets/Scenes/Game.unity",
        "+  m_Name: Scene"
    ),
    entry!(
        "e365ee1",
        "12-25 09:03",
        "示例用户 A",
        "创建项目",
        "README.md",
        "+# TapTap"
    ),
];

pub const FILES: &[(&str, &str)] = &[
    (
        "Assets/Scripts/Game/SaveManager.cs",
        " public void Save()\n {\n+    inventory.SaveItems();\n     player.Save();\n }",
    ),
    (
        "Docs/SaveSystem.md",
        " ## 存档结构\n+每个存档包含角色位置和背包数据。",
    ),
    (
        "Assets/Scenes/Game.unity",
        "-  m_Name: MainScene\n+  m_Name: Game",
    ),
    (
        "Assets/Scripts/Game/PlayerInventory.cs",
        " private void Update()\n {\n-    if (Input.GetKeyDown(KeyCode.Z))\n-    {\n-        GrantDebugSupplies();\n-    }\n+    if (!player.CanInteract) return;\n+    if (Input.GetKeyDown(interactKey))\n+        TryPickup();\n \n     NearbyPickup = FindNearestCollectable();\n }",
    ),
    (
        "Assets/Scripts/UI/HandBookPanel.cs",
        " void Open()\n {\n+    inventory.Refresh();\n     panel.Show();\n }",
    ),
    (
        "ProjectSettings/ProjectSettings.asset",
        "-  defaultScreenWidth: 1280\n+  defaultScreenWidth: 1920",
    ),
    (
        "Assets/AddressableAssetsData/link.xml",
        "+<linker>\n+    <assembly fullname=\"Assembly-CSharp\" preserve=\"all\" />\n+</linker>",
    ),
];
