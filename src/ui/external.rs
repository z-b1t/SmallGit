use super::*;
use gittools::settings::{Compare, Editor, Terminal};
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
    Editor(Option<String>),
    Terminal,
    Compare(Source, File),
    Conflict(File),
}

pub fn open(ui: &mut Ui<'_>, s: &mut State, tool: Open) {
    if matches!(tool, Open::Conflict(_)) && s.settings.conflict_path.is_empty() {
        ui.toast("请先在「设置 → 外部工具」中选择冲突解决程序。");
        return;
    }
    s.request(Job::External(tool));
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
fn editor(v: &Settings) -> git::Result<PathBuf> {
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
        Terminal::GitBash => {
            let git_exe = if !v.git_path.is_empty() {
                Some(PathBuf::from(&v.git_path))
            } else {
                find(&["git.exe"], &[]).ok()
            };
            let bash = git_exe
                .as_deref()
                .and_then(Path::parent)
                .and_then(Path::parent)
                .map(|p| p.join("git-bash.exe"))
                .filter(|p| p.is_file());
            match bash {
                Some(path) => path,
                None => find(&["git-bash.exe"], &[("ProgramFiles", "Git/git-bash.exe")])?,
            }
        }
        Terminal::Custom => PathBuf::from(&v.terminal_path),
    };
    let mut cmd = Command::new(exe);
    match v.terminal {
        Terminal::WindowsTerminal => {
            cmd.arg("-d").arg(&git.root);
        }
        Terminal::GitBash => {
            cmd.arg(format!("--cd={}", git.root.display()));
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

fn blob(git: &Git, spec: &str) -> git::Result<Vec<u8>> {
    git.read(&["cat-file", "blob", spec])
}

fn snapshot(temp: &TempDir, label: &str, name: &str, bytes: &[u8]) -> git::Result<PathBuf> {
    let name = Path::new(name).file_name().ok_or("无效文件名")?;
    let dir = temp.path().join(label);
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(name);
    fs::write(&file, bytes).map_err(|e| e.to_string())?;
    Ok(file)
}

pub(super) fn pair(
    git: &Git,
    src: &Source,
    file: &File,
    temp: &TempDir,
) -> git::Result<[PathBuf; 2]> {
    let path = &file.path;
    let old = file.old.as_ref().unwrap_or(path);
    let before = if matches!(file.code, 'A' | '?') {
        Vec::new()
    } else {
        match src {
            Source::Work => blob(git, &format!(":0:{old}"))?,
            Source::Index => blob(git, &format!("HEAD:{old}"))?,
            Source::History {
                parent: Some(base), ..
            } => blob(git, &format!("{base}:{old}"))?,
            Source::History { parent: None, .. } => Vec::new(),
        }
    };
    let after = if file.code == 'D' {
        Vec::new()
    } else {
        match src {
            Source::Work => {
                let file = work_file(git, path)?;
                if file.metadata().map_err(|e| e.to_string())?.len() > 48 * 1024 * 1024 {
                    return Err("文件超过 48 MiB，已跳过外部比较。".into());
                }
                fs::read(file).map_err(|e| e.to_string())?
            }
            Source::Index => blob(git, &format!(":0:{path}"))?,
            Source::History { oid, .. } => blob(git, &format!("{oid}:{path}"))?,
        }
    };
    Ok([
        snapshot(temp, "before", old, &before)?,
        snapshot(temp, "after", path, &after)?,
    ])
}

pub(super) fn conflict(git: &Git, file: &File, temp: &TempDir) -> git::Result<Command> {
    if file.code != 'U' || !git.status()?.work.contains(file) {
        return Err("冲突状态已变化，请刷新。".into());
    }
    let merged = work_file(git, &file.path)?;
    let mut cmd = Command::new(&git.settings.conflict_path);
    let args = &git.settings.conflict_args;
    let mut files = vec![("{merged}", merged)];
    let entries = git.text(&["ls-files", "--unmerged", "-z", "--", &file.path])?;
    for (index, token) in ["{base}", "{local}", "{remote}"].into_iter().enumerate() {
        if args.contains(token) {
            let stage = (index + 1).to_string();
            let entry = entries
                .split_terminator('\0')
                .filter_map(|s| s.split_once('\t'))
                .find(|(meta, _)| meta.split_whitespace().nth(2) == Some(stage.as_str()));
            let bytes = match entry {
                Some(_) => blob(git, &format!(":{stage}:{}", file.path))?,
                None => Vec::new(),
            };
            files.push((token, snapshot(temp, &stage, &file.path, &bytes)?));
        }
    }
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
            Open::Editor(file) => {
                #[cfg(not(target_os = "macos"))]
                let mut cmd = Command::new(editor(v)?);
                #[cfg(target_os = "macos")]
                let mut cmd = editor(v)?;
                cmd.arg(match file {
                    None => git.root.clone(),
                    Some(path) => work_file(git, &path)?,
                });
                cmd
            }
            Open::Terminal => terminal(git)?,
            Open::Compare(src, file) => {
                let mut cmd = comparison(v)?;
                let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
                cmd.args(pair(git, &src, &file, &dir)?);
                temp = Some(dir);
                cmd
            }
            Open::Conflict(file) => {
                let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
                let cmd = conflict(git, &file, &dir)?;
                temp = Some(dir);
                cmd
            }
        };
        let mut child = command
            .current_dir(&git.root)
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
