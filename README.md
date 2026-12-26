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
| 仓库切换 | 按 `Ctrl+P` 搜索并打开项目。切换仓库标签时，保留各自的文件选择和提交草稿。 |
| 提交历史 | 在提交图中查看分支、标签和合并记录。可按说明、作者或哈希搜索已加载的提交。 |
| 分块暂存 | 逐块暂存、取消暂存或丢弃改动，把同一文件里的不同修改拆成多次提交。 |
| 分支管理 | 单击分支预览历史，双击切换分支。可以从选定的提交创建分支，也可以合并分支。 |
| 远程同步 | 克隆仓库、获取更新、拉取或推送。沿用本机 Git 的凭据助手或 SSH 配置。 |
| 临时贮藏 | 临时保存改动，可包含未跟踪文件。恢复时可以一并还原暂存状态。 |
| 偏好设置 | 配置提交身份、提交模板和差异显示，指定外部编辑器、终端和比较工具。 |

## 下载与运行

两个平台都需要先安装 Git。[发布页](https://github.com/z-b1t/SmallGit/releases/latest)提供安装包和 `SHA256SUMS.txt` 校验文件。

- **Windows x64** · 安装 Git for Windows，解压后运行 `GitTools.exe`。
- **macOS 13 及以上（Apple Silicon）** · 解压后将 `GitTools.app` 拖入「应用程序」。试用版使用临时签名，尚未经过 Apple 公证。[查看安装说明](https://github.com/z-b1t/SmallGit/tree/macos-arm64#macos-试用版)

首次启动时，将本地仓库文件夹拖入窗口，或点击「克隆…」获取远程仓库。更多操作和快捷键见[使用指南](docs/usage.md)。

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

### macOS · Apple Silicon

macOS 打包脚本位于 [macos-arm64 分支](https://github.com/z-b1t/SmallGit/tree/macos-arm64)。在 Apple 芯片 Mac 上安装 Xcode 命令行工具、Python 3 和 arm64 版 Rust，再运行以下命令。

```bash
git clone --branch macos-arm64 https://github.com/z-b1t/SmallGit.git
cd SmallGit
export MACOSX_DEPLOYMENT_TARGET=13.0
cargo test --release --locked --target aarch64-apple-darwin
bash scripts/package-macos.sh
```

打包脚本会编译应用并生成 `dist/GitTools-macOS-arm64.zip`。
