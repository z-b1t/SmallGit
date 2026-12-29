use super::*;
use smallgit::settings::{Compare, Editor, Terminal};
use std::{
    env, fs,
    path::{Component, Path},
    process::Command,
    thread,
};
use tempfile::TempDir;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos::{comparison, editor};
#[cfg(target_os = "macos")]
pub(super) use macos::{is_app, terminal};

pub enum Open {
    Config,
    Folder,
    Reveal(String),
    Editor(Option<String>),
    #[cfg(not(target_os = "macos"))]
    GitBash,
    Terminal,
    Compare(Source, File),
    Conflict(Arc<git::Status>, String),
}

pub fn open(ui: &mut Ui<'_>, s: &mut State, tool: Open) {
    if matches!(tool, Open::Conflict(..)) && s.settings.conflict_path.trim().is_empty() {
        ui.toast("请先在「设置 → 外部工具」中选择冲突解决程序。");
        return;
    }
    s.request(Job::External(tool, s.repo.root.clone()));
}

// Resolve known executables outside the checkout. Never pass a file name through a shell.
#[cfg(not(target_os = "macos"))]
fn find(names: &[&str], locations: &[(&str, &str)]) -> git::Result<PathBuf> {
    let paths = env::var_os("PATH").unwrap_or_default();
    let mut candidates = locations
        .iter()
        .filter_map(|(key, rel)| Some(PathBuf::from(env::var_os(key)?).join(rel)))
        .chain(env::split_paths(&paths).flat_map(|dir| names.iter().map(move |n| dir.join(n))));
    candidates
        .find(|p| p.is_absolute() && p.is_file())
        .ok_or_else(|| {
            format!(
                "未找到 {}，请在「设置 → 外部工具」选择自定义程序。",
                names[0]
            )
        })
}

#[cfg(not(target_os = "macos"))]
fn editor(v: &Settings) -> git::Result<Command> {
    editor_path(v).map(Command::new)
}

#[cfg(not(target_os = "macos"))]
fn editor_path(v: &Settings) -> git::Result<PathBuf> {
    match v.editor {
        Editor::VSCode => find(
            &["Code.exe"],
            &[
                ("LOCALAPPDATA", "Programs/Microsoft VS Code/Code.exe"),
                ("ProgramFiles", "Microsoft VS Code/Code.exe"),
            ],
        ),
        Editor::Rider => find(
            &["rider64.exe", "rider.exe"],
            &[("LOCALAPPDATA", "Programs/Rider/bin/rider64.exe")],
        ),
        Editor::VisualStudio => {
            for year in ["18", "2022", "2019"] {
                for edition in ["Community", "Professional", "Enterprise"] {
                    let relative =
                        format!("Microsoft Visual Studio/{year}/{edition}/Common7/IDE/devenv.exe");
                    for key in ["ProgramFiles", "ProgramFiles(x86)"] {
                        if let Some(base) = env::var_os(key) {
                            let exe = PathBuf::from(base).join(&relative);
                            if exe.is_file() {
                                return Ok(exe);
                            }
                        }
                    }
                }
            }
            find(&["devenv.exe"], &[])
        }
        Editor::Custom => Ok(v.editor_path.clone().into()),
    }
}

fn repo_directory(git: &Git) -> git::Result<PathBuf> {
    // Git for Windows reports drive:/path. Explorer expects a native path,
    // without the verbatim prefix produced by canonicalize().
    let root = std::path::absolute(&git.root).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    let root = {
        let path = root.to_str().ok_or("仓库路径编码无效")?;
        match path.strip_prefix(r"\\?\UNC\") {
            Some(unc) => PathBuf::from(format!(r"\\{unc}")),
            None => PathBuf::from(
                path.strip_prefix(r"\\?\")
                    .unwrap_or(path)
                    .replace('/', "\\"),
            ),
        }
    };
    if !root.is_dir() {
        return Err(format!("仓库目录不存在或无法访问：{}", root.display()));
    }
    Ok(root)
}

fn file_manager() -> git::Result<Command> {
    #[cfg(windows)]
    let exe = find(&["explorer.exe"], &[("SystemRoot", "explorer.exe")])?;
    #[cfg(target_os = "macos")]
    let exe = "/usr/bin/open";
    #[cfg(not(any(windows, target_os = "macos")))]
    let exe = "xdg-open";
    Ok(Command::new(exe))
}

pub(super) fn folder(git: &Git) -> git::Result<Command> {
    let mut cmd = file_manager()?;
    cmd.arg(repo_directory(git)?);
    Ok(cmd)
}

pub(super) fn reveal(git: &Git, path: &str) -> git::Result<Command> {
    work_file(git, path)?;
    let mut full = repo_directory(git)?;
    full.extend(Path::new(path).components());
    let mut cmd = file_manager()?;
    #[cfg(windows)]
    cmd.arg("/select,").arg(full);
    #[cfg(target_os = "macos")]
    cmd.arg("-R").arg(full);
    #[cfg(not(any(windows, target_os = "macos")))]
    cmd.arg(full.parent().ok_or("无效的文件目录")?);
    Ok(cmd)
}

#[cfg(not(target_os = "macos"))]
pub(super) fn git_bash(git: &Git) -> git::Result<Command> {
    let root = repo_directory(git)?;
    let git_exe = if git.settings.git_path.is_empty() {
        find(&["git.exe"], &[]).ok()
    } else {
        Some(PathBuf::from(&git.settings.git_path))
    };
    // Git for Windows ships git.exe in cmd, bin or mingw64/bin.
    let bundled = git_exe
        .as_deref()
        .filter(|p| p.is_absolute())
        .and_then(Path::parent)
        .and_then(Path::parent)
        .and_then(|dir| {
            if matches!(dir.file_name()?.to_str()?, "mingw64" | "mingw32" | "usr") {
                dir.parent()
            } else {
                Some(dir)
            }
        })
        .map(|dir| dir.join("git-bash.exe"))
        .filter(|p| p.is_file());
    let exe = match bundled {
        Some(path) => path,
        None => find(
            &["git-bash.exe"],
            &[
                ("ProgramFiles", "Git/git-bash.exe"),
                ("LOCALAPPDATA", "Programs/Git/git-bash.exe"),
            ],
        )
        .map_err(|_| "未找到 Git Bash。请安装 Git for Windows，或在设置中指定其 git.exe 路径。")?,
    };
    let mut cmd = Command::new(exe);
    cmd.current_dir(&root)
        .arg(format!("--cd={}", root.display()));
    Ok(cmd)
}

#[cfg(not(target_os = "macos"))]
pub(super) fn terminal(git: &Git) -> git::Result<Command> {
    let v = &git.settings;
    let exe = match v.terminal {
        Terminal::PowerShell => find(
            &["pwsh.exe", "powershell.exe"],
            &[
                ("ProgramFiles", "PowerShell/7/pwsh.exe"),
                (
                    "SystemRoot",
                    "System32/WindowsPowerShell/v1.0/powershell.exe",
                ),
            ],
        )?,
        Terminal::CommandPrompt => find(&["cmd.exe"], &[("SystemRoot", "System32/cmd.exe")])?,
        Terminal::WindowsTerminal => find(
            &["wt.exe"],
            &[("LOCALAPPDATA", "Microsoft/WindowsApps/wt.exe")],
        )?,
        Terminal::GitBash => return git_bash(git),
        Terminal::Custom => PathBuf::from(&v.terminal_path),
    };
    let root = repo_directory(git)?;
    let mut cmd = Command::new(exe);
    cmd.current_dir(&root);
    #[cfg(windows)]
    if matches!(v.terminal, Terminal::PowerShell | Terminal::CommandPrompt) {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x10;
        cmd.creation_flags(CREATE_NEW_CONSOLE);
    }
    match v.terminal {
        Terminal::WindowsTerminal => {
            cmd.arg("-d").arg(&root);
        }
        Terminal::CommandPrompt => {
            cmd.arg("/D");
        }
        _ => {}
    }
    Ok(cmd)
}

#[cfg(not(target_os = "macos"))]
fn comparison(v: &Settings) -> git::Result<Command> {
    let mut cmd = match v.compare {
        Compare::BeyondCompare => Command::new(find(
            &["BCompare.exe"],
            &[
                ("ProgramFiles", "Beyond Compare 5/BCompare.exe"),
                ("ProgramFiles", "Beyond Compare 4/BCompare.exe"),
                ("ProgramFiles(x86)", "Beyond Compare 4/BCompare.exe"),
            ],
        )?),
        Compare::WinMerge => Command::new(find(
            &["WinMergeU.exe"],
            &[
                ("ProgramFiles", "WinMerge/WinMergeU.exe"),
                ("ProgramFiles(x86)", "WinMerge/WinMergeU.exe"),
            ],
        )?),
        Compare::Custom => Command::new(&v.compare_path),
    };
    match v.compare {
        Compare::BeyondCompare => {
            cmd.arg("/solo");
        }
        Compare::WinMerge => {
            cmd.arg("/s-");
        }
        Compare::Custom => {}
    }
    Ok(cmd)
}

fn work_file(git: &Git, path: &str) -> git::Result<PathBuf> {
    let name = Path::new(path);
    if !name.components().all(|p| matches!(p, Component::Normal(_))) {
        return Err("文件路径无效。".into());
    }
    let path = git.root.join(name);
    if !path.symlink_metadata().is_ok_and(|m| m.is_file())
        || !path
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(git.root.canonicalize().map_err(|e| e.to_string())?)
    {
        return Err("工作区文件不存在或不是仓库中的普通文件。".into());
    }
    Ok(path)
}

fn snapshot(temp: &TempDir, label: &str, name: &str) -> git::Result<PathBuf> {
    let name = Path::new(name).file_name().ok_or("无效文件名")?;
    Ok(temp.path().join(label).join(name))
}

pub(super) fn pair(
    git: &Git,
    src: &Source,
    file: &File,
    temp: &TempDir,
) -> git::Result<[PathBuf; 2]> {
    let work = if matches!(src, Source::Work) && file.code != 'D' {
        Some(fs::File::open(work_file(git, &file.path)?).map_err(|e| e.to_string())?)
    } else {
        None
    };
    let [before, after] = src.objects(file);
    let left = snapshot(temp, "before", file.old.as_ref().unwrap_or(&file.path))?;
    let right = snapshot(temp, "after", &file.path)?;
    let mut exports = vec![(before, left.clone())];
    if work.is_none() {
        exports.push((after, right.clone()));
    }
    git.export_snapshots(exports, work.map(|f| (f, right.clone())))?;
    Ok([left, right])
}

pub(super) fn conflict(
    git: &Git,
    expected: &git::Status,
    path: &str,
    temp: &TempDir,
) -> git::Result<Command> {
    let now = git.status()?;
    let stages = now.unmerged.get(path).ok_or("冲突已不存在，请刷新。")?;
    if now.head != expected.head || expected.unmerged.get(path) != Some(stages) {
        return Err("冲突状态已变化，请刷新。".into());
    }
    if !stages.supported() {
        return Err("请用 Git 处理符号链接、子模块或复杂冲突。".into());
    }
    let merged = work_file(git, path)?;
    let mut cmd = Command::new(&git.settings.conflict_path);
    let args = &git.settings.conflict_args;
    let mut files = vec![("{merged}", merged)];
    let mut exports = Vec::new();
    for (index, (token, name)) in ["{base}", "{local}", "{remote}"]
        .into_iter()
        .zip(stages.objects())
        .enumerate()
    {
        if args.contains(token) {
            let stage = (index + 1).to_string();
            let copy = snapshot(temp, &stage, path)?;
            exports.push((name, copy.clone()));
            files.push((token, copy));
        }
    }
    git.export_snapshots(exports, None)?;
    for arg in args.lines().map(str::trim).filter(|a| !a.is_empty()) {
        // Expand the original argument only, never placeholders inside a file name.
        let mut rest = arg;
        let mut expanded = String::new();
        while let Some((pos, token, path)) = files
            .iter()
            .filter_map(|(t, p)| Some((rest.find(t)?, t, p)))
            .min_by_key(|v| v.0)
        {
            expanded.push_str(&rest[..pos]);
            expanded.push_str(path.to_str().ok_or("文件路径编码无效")?);
            rest = &rest[pos + token.len()..];
        }
        expanded.push_str(rest);
        cmd.arg(expanded);
    }
    Ok(cmd)
}

impl Open {
    pub fn launch(self, git: &Git) -> git::Result<()> {
        let v = &git.settings;
        let mut temp = None;
        let mut command = match self {
            Open::Config => {
                let path = git
                    .root
                    .join(git.text(&["rev-parse", "--git-path", "config"])?);
                let mut cmd = editor(v)?;
                cmd.arg(path.canonicalize().map_err(|e| e.to_string())?);
                cmd
            }
            Open::Editor(file) => {
                let mut cmd = editor(v)?;
                cmd.arg(match file {
                    None => git.root.clone(),
                    Some(path) => work_file(git, &path)?,
                });
                cmd
            }
            Open::Folder => folder(git)?,
            Open::Reveal(path) => reveal(git, &path)?,
            #[cfg(not(target_os = "macos"))]
            Open::GitBash => git_bash(git)?,
            Open::Terminal => terminal(git)?,
            Open::Compare(src, file) => {
                let mut cmd = comparison(v)?;
                let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
                cmd.args(pair(git, &src, &file, &dir)?);
                temp = Some(dir);
                cmd
            }
            Open::Conflict(expected, path) => {
                let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
                let cmd = conflict(git, &expected, &path, &dir)?;
                temp = Some(dir);
                cmd
            }
        };
        if command.get_current_dir().is_none() {
            command.current_dir(&git.root);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("无法启动外部工具，请检查设置。{e}"))?;
        #[cfg(target_os = "macos")]
        if command.get_program() == "/usr/bin/open" {
            if !child.wait().map_err(|e| e.to_string())?.success() {
                return Err("无法打开应用，请检查是否已安装，或在设置中选择自定义程序。".into());
            }
            return Ok(());
        }
        thread::spawn(move || {
            let _ = child.wait();
            drop(temp);
        });
        Ok(())
    }
}
