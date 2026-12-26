use super::*;
use gittools::settings::{Compare, Editor, Terminal};
use std::{
    env, fs,
    path::{Component, Path},
    process::Command,
    thread,
};
use tempfile::TempDir;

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
    let dir = temp.path().join(label);
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join(name))
}

fn export(git: &Git, path: &Path, blob: Option<git::Blob>) -> git::Result<()> {
    match blob {
        Some(blob) => git.export_blob(blob, path),
        None => fs::File::create_new(path)
            .map(|_| ())
            .map_err(|e| e.to_string()),
    }
}

pub(super) fn pair(
    git: &Git,
    src: &Source,
    file: &File,
    temp: &TempDir,
) -> git::Result<[PathBuf; 2]> {
    use std::io::Read;
    const LARGE: &str = "文件超过 48 MiB，已跳过外部比较。";
    let work = if matches!(src, Source::Work) && file.code != 'D' {
        let f = fs::File::open(work_file(git, &file.path)?).map_err(|e| e.to_string())?;
        if f.metadata().map_err(|e| e.to_string())?.len() > git::EXTERNAL_BYTES {
            return Err(LARGE.into());
        }
        Some(f)
    } else {
        None
    };
    let blobs = git.blobs(src.objects(file))?;
    if blobs.iter().flatten().any(|b| b.size > git::EXTERNAL_BYTES) {
        return Err(LARGE.into());
    }
    let [before, after] = blobs;
    let left = snapshot(temp, "before", file.old.as_ref().unwrap_or(&file.path))?;
    let right = snapshot(temp, "after", &file.path)?;
    export(git, &left, before)?;
    if let Some(f) = work {
        let mut out = fs::File::create_new(&right).map_err(|e| e.to_string())?;
        let n = std::io::copy(&mut f.take(git::EXTERNAL_BYTES + 1), &mut out)
            .map_err(|e| e.to_string())?;
        if n > git::EXTERNAL_BYTES {
            return Err(LARGE.into());
        }
    } else {
        export(git, &right, after)?;
    }
    Ok([left, right])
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
            let name = entry.map(|_| format!(":{stage}:{}", file.path));
            let [blob] = git.blobs([name])?;
            let copy = snapshot(temp, &stage, &file.path)?;
            export(git, &copy, blob)?;
            files.push((token, copy));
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
                let mut cmd = Command::new(editor(v)?);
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
        thread::spawn(move || {
            let _ = child.wait();
            drop(temp);
        });
        Ok(())
    }
}
