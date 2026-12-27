use super::*;

pub(in crate::ui) fn is_app(path: &Path) -> bool {
    path.is_absolute()
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        && path.join("Contents/Info.plist").is_file()
}

fn application(name: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new("/usr/bin/open");
    cmd.arg("-a").arg(name);
    cmd
}

pub(super) fn editor(v: &Settings) -> git::Result<Command> {
    Ok(match v.editor {
        Editor::VSCode => application("Visual Studio Code"),
        Editor::Rider => application("Rider"),
        Editor::Custom if is_app(Path::new(&v.editor_path)) => application(&v.editor_path),
        Editor::Custom => Command::new(&v.editor_path),
    })
}

pub(in crate::ui) fn terminal(git: &Git) -> git::Result<Command> {
    let v = &git.settings;
    let mut cmd = match v.terminal {
        Terminal::MacTerminal => application("Terminal"),
        Terminal::Custom if is_app(Path::new(&v.terminal_path)) => application(&v.terminal_path),
        Terminal::Custom => {
            let mut cmd = Command::new(&v.terminal_path);
            cmd.current_dir(&git.root);
            return Ok(cmd);
        }
    };
    cmd.arg(&git.root);
    Ok(cmd)
}

pub(super) fn comparison(v: &Settings) -> git::Result<Command> {
    match v.compare {
        Compare::Custom => Ok(Command::new(&v.compare_path)),
        Compare::VSCode => {
            // The GUI launcher exits before the editor has read our temporary files.
            let installed = PathBuf::from("Visual Studio Code.app/Contents/Resources/app/bin/code");
            let path = env::var_os("PATH").unwrap_or_default();
            let exe = [
                PathBuf::from("/Applications"),
                env::home_dir().unwrap_or_default().join("Applications"),
            ]
            .into_iter()
            .map(|base| base.join(&installed))
            .chain([
                PathBuf::from("/opt/homebrew/bin/code"),
                PathBuf::from("/usr/local/bin/code"),
            ])
            .chain(env::split_paths(&path).map(|dir| dir.join("code")))
            .find(|file| git::is_executable(file))
            .ok_or("未找到 VS Code 的 code 命令，请安装或在设置中选择自定义比较程序。")?;
            let mut cmd = Command::new(exe);
            cmd.args(["--wait", "--diff"]);
            Ok(cmd)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_and_app_paths_are_separate_arguments() {
        let git = Git::new("/tmp/目录 & $(demo)".into());
        let cmd = terminal(&git).unwrap();
        assert_eq!(cmd.get_program(), "/usr/bin/open");
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            ["-a", "Terminal", "/tmp/目录 & $(demo)"]
        );
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("Demo Editor.app");
        fs::create_dir_all(app.join("Contents")).unwrap();
        fs::write(app.join("Contents/Info.plist"), "").unwrap();
        let v = Settings {
            editor: Editor::Custom,
            editor_path: app.display().to_string(),
            ..Settings::default()
        };
        let cmd = editor(&v).unwrap();
        assert_eq!(cmd.get_args().nth(1), Some(app.as_os_str()));
        assert!(!git::is_executable(&app));
    }
}
