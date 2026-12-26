<p align="center">
  <img src="assets/gittools.png" width="76" height="76" alt="GitTools 图标">
</p>

<h1 align="center">GitTools</h1>

<p align="center">
  <strong>用 Rust 和 CPUI 构建的轻量级 Git 桌面客户端</strong><br>
  在一个窗口里切换仓库、查看历史、按区块提交。
</p>

<p align="center">
  <a href="https://github.com/z-b1t/SmallGit/releases/latest/download/GitTools-Windows-x64.zip"><strong>下载 Windows x64 版</strong></a> ·
  <a href="https://github.com/z-b1t/SmallGit/releases/latest/download/GitTools-macOS-arm64.zip"><strong>下载 macOS arm64 试用版</strong></a><br>
  <a href="https://github.com/z-b1t/SmallGit/releases/latest">发布说明</a> ·
  <a href="docs/usage.md">使用指南</a> ·
  <a href="LICENSE">MIT 许可证</a>
</p>

## 界面预览

以下截图展示 Windows 版。macOS 的安装方法和快捷键见 [macOS 试用版](#macos-试用版)。

![GitTools 工作区，上方显示分支合并历史，下方并排显示暂存区、未暂存文件和代码差异](docs/screenshots/workspace.png)

<details>
<summary>文件状态与提交</summary>

在「文件状态」中核对已暂存的文件，填写提交说明。图中只会提交快捷键相关的 3 个文件，搜索逻辑等改动仍留在工作区。

![文件状态页，3 个文件已暂存，5 个文件未暂存，底部显示提交说明](docs/screenshots/commit.png)

</details>

<details>
<summary>差异显示设置</summary>

可以调整行号和上下文行数，也可以隐藏空白字符的变化。下方的示例会随设置更新。

![差异显示设置和代码预览](docs/screenshots/preferences.png)

</details>

## 主要功能

| 功能 | 用法 |
| --- | --- |
| 仓库切换 | 按 `⌘P`（Windows 上按 `Ctrl+P`）搜索并打开项目。切换仓库标签时，保留各自的文件选择和提交草稿。 |
| 提交历史 | 在提交图中查看分支、标签和合并记录。可按说明、作者或哈希搜索已加载的提交。 |
| 分块暂存 | 逐块暂存、取消暂存或丢弃改动，把同一文件里的不同修改拆成多次提交。 |
| 分支管理 | 单击分支预览历史，双击切换分支。可以从选定的提交创建分支，也可以合并分支。 |
| 远程同步 | 克隆仓库、获取更新、拉取或推送。沿用本机 Git 的凭据助手或 SSH 配置。 |
| 临时贮藏 | 临时保存改动，可包含未跟踪文件。恢复时可以一并还原暂存状态。 |
| 偏好设置 | 配置提交身份、提交模板和差异显示，指定外部编辑器、终端和比较工具。 |

## 下载与运行

两个平台都需要先安装 Git。[发布页](https://github.com/z-b1t/SmallGit/releases/latest)提供安装包和 `SHA256SUMS.txt` 校验文件。

- **Windows x64** · 安装 Git for Windows，解压后运行 `GitTools.exe`。
- **macOS 13 及以上（Apple Silicon）** · 下载 [Mac 试用版](https://github.com/z-b1t/SmallGit/releases/latest/download/GitTools-macOS-arm64.zip)，按下方步骤安装。

首次启动时，将本地仓库文件夹拖入窗口，或点击「克隆…」获取远程仓库。更多操作和快捷键见[使用指南](docs/usage.md)。

## macOS 试用版

1. 在终端运行 `xcode-select --install` 安装包含 Git 的 Xcode 命令行工具，也可以使用 Homebrew 安装的 Git。
2. 解压 `GitTools-macOS-arm64.zip`，将 `GitTools.app` 拖入「应用程序」。试用版使用临时签名，尚未经过 Apple 公证。若系统拦截启动，建议在受信任的 Mac 上[从源码构建](#macos-本地构建)。
3. GitTools 会在 `PATH` 和常见安装位置查找 Git。若未找到，请在「设置 → Git 与分支」中指定 Git 的绝对路径。

**快捷键和设置** · 使用指南中的 `Ctrl` 在 Mac 上对应 `⌘`，按 `⌘R` 或 `F5` 刷新。设置、最近打开的仓库和标签记录保存在 `~/Library/Application Support/GitTools/`。

**外部工具** · 支持 Terminal、VS Code、Rider 和自定义程序。编辑器和终端可直接选择 `.app`。文件比较默认使用 VS Code 的 `code --wait --diff`。自定义比较或冲突解决工具时，请选择能等到文件关闭才退出的命令行程序。进程退出后，GitTools 会清理临时文件。

## 开源许可

GitTools 采用 [MIT 许可证](LICENSE) 开源。第三方依赖沿用各自的许可证。

## 从源码构建

### Windows x64

安装 Git for Windows、Rust MSVC 工具链和 Visual Studio 的「使用 C++ 的桌面开发」工作负载。构建和测试已在 Rust 1.96 上验证。

```powershell
git clone https://github.com/z-b1t/SmallGit.git
cd SmallGit
cargo build --release --locked
cargo test --release --locked
.\target\release\gittools.exe
```

如需打包，在项目根目录用 PowerShell 7 运行 `pwsh -File scripts/package.ps1`。脚本会更新根目录的 `GitTools.exe`，并生成 `dist/GitTools-Windows-x64.zip`。

### macOS 本地构建

在 Apple Silicon Mac 上安装 Xcode 命令行工具、Python 3 和原生 arm64 版 Rust。自动构建使用 Rust 1.96.0。已检出 `macos-arm64` 分支时，可直接在仓库根目录从 `export` 开始执行。

```bash
git clone --branch macos-arm64 https://github.com/z-b1t/SmallGit.git
cd SmallGit
export MACOSX_DEPLOYMENT_TARGET=13.0
cargo test --release --locked --target aarch64-apple-darwin
bash scripts/package-macos.sh
```

脚本使用 `lipo` 确认应用仅包含 arm64 架构，校验签名后生成 `dist/GitTools-macOS-arm64.zip` 并输出 SHA-256 校验值。

**签名与公证** · 默认使用临时签名。正式分发时，在已配置签名证书和公证凭据的 Mac 上同时设置 `MACOS_SIGN_IDENTITY`（Developer ID Application 签名身份）和 `MACOS_NOTARY_PROFILE`（`notarytool` 钥匙串配置名），再运行 `bash scripts/package-macos.sh`。脚本会签名、提交公证并附加公证票据。

**自动构建** · 在包含 macOS 工作流的 `macos-arm64` 或 `master` 分支上，推送源码、测试、Cargo 配置或 Mac 打包文件的变更会触发 GitHub Actions。仓库变量 `MACOS_BUILD_RUNNER` 可指定运行器。测试使用运行器的本机架构，应用始终按 `aarch64-apple-darwin` 构建。测试包保留 30 天。

## 发布 Windows 和 macOS 版本

在包含 `.github/workflows/release.yml` 的分支上更新 `Cargo.toml`、`Cargo.lock` 和相关文档，提交并推送。确认待发布的提交后，推送与项目版本一致的 `vX.Y.Z` 标签。以下示例以 0.5.3 为发布版本。

```bash
git tag v0.5.3
git push origin refs/tags/v0.5.3
```

发布工作流会分别测试并打包 Windows x64 和 macOS arm64 版本，校验两个 ZIP，再将它们和 `SHA256SUMS.txt` 一起上传到同一个 GitHub Release。普通分支推送不会创建 Release。
