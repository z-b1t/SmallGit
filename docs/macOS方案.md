# SmallGit macOS 版实施方案

**建议沿用现有 Rust、CPUI 和本机 Git，一套源码维护 Windows 与 macOS。** 先做 Apple Silicon 版，最低系统暂定 macOS 13。第一份交付物是可从 Finder 双击的 `SmallGit.app`，能完成从打开仓库到提交、退出、恢复标签的完整流程。公开分发用签名并公证的 ZIP。需要支持 Intel 时，再加第二个架构并合并成 Universal 2。

## 可行性与工作量

基线为 [SmallGit 0.5.1](../Cargo.toml)，提交 `e6191c0`。锁定的 CPUI 0.4.3 随包 README 将 macOS 13 列为已验证平台。检查其源码可见 macOS 原生文件选择器和 Command 键映射。SmallGit 已在 [窗口入口](../src/ui/mod.rs) 对 Windows 单独绘制标题栏，其他平台使用系统窗口装饰。[打开仓库目录](../src/ui/chrome.rs) 和 [打开比较链接](../src/ui/composer.rs) 都已有 macOS 分支。

本次在 Windows 上用 Rust 1.96.0、独立的目标标准库及原有 `Cargo.lock`，设置 `MACOSX_DEPLOYMENT_TARGET=13.0`，对主项目执行了以下检查。**两条均通过**，覆盖库、桌面程序和测试代码。尚未在 macOS 链接、运行测试或启动窗口，独立的早期原型不在范围内。

```sh
cargo check --locked --all-targets --target aarch64-apple-darwin
cargo check --locked --all-targets --target x86_64-apple-darwin
```

按一名熟悉 Rust 桌面开发的工程师估算，各阶段工作量可相加。假设可使用一台 Apple Silicon Mac，现有框架无需大改，公开发行时证书和公证凭据已就绪。

| 阶段 | 可交付结果与验收 | 人日 |
| --- | --- | ---: |
| 1. 真机验证 | 在 Mac 上运行现有测试、链接 Release、打开真实窗口。从 Finder 启动最小应用包，验证中文输入、仓库选择、历史和差异 | 0.5–1 |
| 2. 本地试用 | 完成 Git 定位、配置保存、标签恢复、快捷键和基础打包。用中文路径仓库完成分块暂存和提交，退出后能恢复 | 1.5–2 |
| 3. 日常使用 | 接入终端、编辑器和外部比较，验证克隆、认证、同步、取消、钩子和签名提交，补自动化测试 | 2–3 |
| 4. 公开发行 | 自动构建、图标与许可清单、签名、公证、下载后首次启动及 Windows 回归 | 1–2 |

**本地试用累计 2–3 人日，Apple Silicon 公开版累计 5–8 人日。** 需要 Intel 时另计 1–2 人日做双架构构建和回归。设备、证书申请和外部服务等待时间另算。第一阶段若发现 CPUI 窗口或输入法问题，先用最小示例定位，再调整估算。

## 代码改造顺序

### 1. 先让 Finder 启动的应用可用

- **保存用户数据。** [Library::default](../src/ui/library.rs) 只从 `LOCALAPPDATA` 派生 `recent.txt`，`settings.toml` 和 `tabs.txt` 也依赖这一路径。缺少该变量时，设置保存会报错，最近仓库和标签不会写入。提取 `app_data_dir()`，Windows 保持原路径，macOS 使用 `~/Library/Application Support/SmallGit/`。沿用现有格式和临时文件替换逻辑，测试注入临时目录。目录不可写要提示用户。[Apple 应用数据目录](https://developer.apple.com/documentation/foundation/url/applicationsupportdirectory)
- **统一定位 Git。** [Settings::git_program](../src/settings.rs) 目前默认返回 `git`。从 Finder 启动时不能假设有终端的完整环境。用户指定绝对路径时只验证该路径，失败应显示错误。自动模式从进程 `PATH` 中的绝对目录收集候选，再补充 `/opt/homebrew/bin/git`、`/usr/local/bin/git`。去重后把 `/usr/bin/git` 排在最后，避免抢先触发开发工具安装提示。首次解析在后台完成，用 `git --version` 验证候选，设置页和所有 Git 操作共用选中的绝对路径。显示路径和版本，设置变化或启动失败时重新检测。未找到 Git 时允许进入设置，提供 `xcode-select --install` 或手选已有 Git 的指引。[Homebrew 安装目录](https://docs.brew.sh/Installation) · [Apple 命令行工具](https://developer.apple.com/documentation/xcode/installing-the-command-line-tools/)
- **处理路径差异。** 按 `git rev-parse --show-toplevel` 返回的工作区根识别标签。对已有目录在后台解析别名，验证软链接、`/var` 与 `/private/var`、大小写敏感卷及不同 worktree。路径比较不统一转小写。Git 返回的文件名保持原样传回，覆盖重音组合字符、空格、中文、可执行位和符号链接。
- **快捷键与退出。** [主窗口](../src/ui/mod.rs) 已使用 `Shortcut::command`。用同一对象的显示文本替换 [菜单](../src/ui/chrome.rs) 和 [帮助](../src/ui/dialogs.rs) 里写死的 `Ctrl+`，为 Mac 增加 `⌘R` 刷新，保留 F5。验证 `⌘W` 只关闭当前标签且保护草稿，`⌘Q` 和关闭窗口都执行写操作保护与会话保存。维持现有草稿不跨重启保存的规则。

### 2. 补齐外部工具和远程任务

| 位置 | 具体改动 | 验收要点 |
| --- | --- | --- |
| [偏好设置](../src/ui/preferences.rs)、[设置模型](../src/settings.rs) | 按平台提供预设和默认值。Mac 默认 Terminal，编辑器提供 VS Code、Rider 和自定义。移除 Mac 文件选择器的 `exe` 过滤。Git 与命令行工具校验可执行文件，编辑器可接受 `.app` 目录 | 选无扩展名的 Git、带空格的应用及无执行权限文件。旧 Windows 配置仍能读取 |
| [外部工具](../src/ui/external.rs) | 普通打开用 `/usr/bin/open` 分参数传入应用与路径。现有代码在启动进程退出时删除临时快照，直接转交给 `open` 可能提前清理。比较用 `code --wait --diff`，冲突工具沿用可等待退出的自定义命令。后台等待完成后再释放临时目录 | 编辑器已经运行时仍能查看两份快照，关闭比较页后才清理。冲突仅写回指定文件，仍需手动标记解决。[VS Code CLI](https://code.visualstudio.com/docs/configure/command-line) |
| [进程管理](../src/git/process.rs) | Windows 保留 Job Object。Mac 在启动前用 `CommandExt::process_group(0)` 创建独立进程组。超时或取消时仅向此次调用的组发终止信号，宽限期后清理仍存活的组并回收子进程。限制管道等待时间 | 用可阻塞的测试助手模拟 SSH，验证停止后界面恢复、同组助手退出、另一仓库任务不受影响。取消推送后刷新并提示核对远端。[Rust 进程组](https://doc.rust-lang.org/std/os/unix/process/trait.CommandExt.html#tymethod.process_group) |
| [后台获取](../src/ui/fetch.rs)、[Git 执行入口](../src/git/process.rs) | 复用用户的 Git 凭据助手、SSH agent 和签名配置。对 Git 子进程补齐所选 Git 和辅助工具需要的搜索路径，保持自动获取默认关闭 | 从 Finder 分别测试 HTTPS、SSH、首次认证失败、缺少签名工具和钩子失败。后台获取不能卡在交互提示，错误信息隐藏凭据 |

平台差异集中在数据目录、程序查找、启动外部工具和进程管理四处。历史、提交图、状态解析、补丁、分支和标签业务逻辑继续共用。保留窗口内菜单，完整系统菜单栏、自动更新、内置 Git 和 Mac App Store 发行可单独评估。

## 构建与发布

开发阶段使用装有原生 arm64 Rust 工具链、Git 和 Xcode 命令行工具的 Apple Silicon Mac。只有 Windows 开发机时，可将构建和自动化测试放到 macOS CI，再下载产物做真机验收。首次真机验证从源码根目录执行以下命令。部署版本还需写入应用的 `LSMinimumSystemVersion`。[Rust macOS 目标与 SDK](https://doc.rust-lang.org/rustc/platform-support/apple-darwin.html)

```sh
export MACOSX_DEPLOYMENT_TARGET=13.0
git --version
xcrun --sdk macosx --show-sdk-path
cargo test --release --locked
cargo build --release --locked --target aarch64-apple-darwin
./target/aarch64-apple-darwin/release/smallgit "/绝对路径/测试仓库"
```

1. **组装应用。** 新增 `scripts/package-macos.sh` 和 `packaging/macos/Info.plist.in`，保留 [Windows 打包脚本](../scripts/package.ps1)。将二进制放入 `SmallGit.app/Contents/MacOS/SmallGit`，在 `Contents/Info.plist` 填入稳定的 Bundle ID、对应的可执行名、版本及最低系统。图标、使用说明和按 macOS 目标收集的依赖许可放入 `Contents/Resources/`。开发包可用本地临时签名做真机测试。[Apple 应用包结构](https://developer.apple.com/documentation/bundleresources/placing-content-in-a-bundle)
2. **按需合并 Intel。** 增装 `x86_64-apple-darwin` 目标，使用同一锁文件和部署版本构建。用 `lipo -create` 合并两个可执行文件，`lipo -archs` 检查结果，合并后再签名。两个架构分别验证后才标注 Universal 2。[Apple 通用二进制指南](https://developer.apple.com/documentation/apple-silicon/building-a-universal-macos-binary)
3. **公开发行。** 使用 Developer ID Application 证书签名，开启 Hardened Runtime 和安全时间戳。用 `ditto` 压缩应用，`xcrun notarytool submit … --wait` 提交，确认结果为 `Accepted` 并检查日志。将票据用 `xcrun stapler staple` 附到 `.app`，验证后重新压缩为 `dist/SmallGit-macOS-arm64.zip`。证书和凭据只由受保护的发布任务读取。[Apple 公证要求](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution) · [ZIP 与公证票据流程](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow)

## 发布验收

- **自动化**　Windows 与 macOS 均运行 `cargo test --release --locked`，扩展 [真实 Git 测试](../tests/real_git/) 和 [离屏界面测试](../tests/ui/)。用临时仓库和本地裸仓库覆盖分块暂存、撤销、提交、分支、冲突、贮藏、克隆、同步和拒绝推送。确认取消暂存不改工作区，提交只包含已暂存内容。
- **桌面实测**　在最低承诺版本和较新系统上，从 Finder 启动应用，测试未装 Git、系统 Git、Homebrew Git 三种环境。检查 Retina 缩放、触控板、中文输入、拖入仓库、剪贴板、受限目录拒绝访问、重启恢复和大仓库切换。缺少最低版本实测时只标注已验证范围。
- **分发实测**　在另一台 Mac 或干净系统中通过浏览器下载最终 ZIP，解压拖入“应用程序”，断网首次打开。核对签名、公证票据及 Gatekeeper 行为，确认能浏览本地仓库。联网后再用专用测试远端完成一次拉取与推送。
