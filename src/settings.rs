use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MergeMode {
    #[default]
    PreferFastForward,
    FastForwardOnly,
    NoFastForward,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullMode {
    #[default]
    FastForwardOnly,
    Merge,
    Rebase,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Editor {
    #[default]
    VSCode,
    Rider,
    #[cfg(not(target_os = "macos"))]
    VisualStudio,
    Custom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Terminal {
    #[cfg(target_os = "macos")]
    #[default]
    MacTerminal,
    #[cfg(not(target_os = "macos"))]
    #[default]
    PowerShell,
    #[cfg(not(target_os = "macos"))]
    CommandPrompt,
    #[cfg(not(target_os = "macos"))]
    GitBash,
    #[cfg(not(target_os = "macos"))]
    WindowsTerminal,
    Custom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Compare {
    #[cfg(target_os = "macos")]
    #[default]
    VSCode,
    #[cfg(not(target_os = "macos"))]
    #[default]
    BeyondCompare,
    #[cfg(not(target_os = "macos"))]
    WinMerge,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub dark: bool,
    pub git_path: String,
    pub merge: MergeMode,
    pub pull: PullMode,
    pub template: String,
    pub line_numbers: bool,
    pub show_spaces: bool,
    pub context: usize,
    pub ignore_space: bool,
    pub refresh_focus: bool,
    pub fetch_minutes: usize,
    pub page: usize,
    pub preload: bool,
    pub cached_tabs: usize,
    pub preload_mib: usize,
    pub editor: Editor,
    pub editor_path: String,
    pub terminal: Terminal,
    pub terminal_path: String,
    pub compare: Compare,
    pub compare_path: String,
    pub conflict_path: String,
    pub conflict_args: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: false,
            git_path: String::new(),
            merge: MergeMode::default(),
            pull: PullMode::default(),
            template: String::new(),
            line_numbers: true,
            show_spaces: true,
            context: 3,
            ignore_space: false,
            refresh_focus: true,
            fetch_minutes: 0,
            page: crate::git::PAGE,
            preload: true,
            cached_tabs: 3,
            preload_mib: 32,
            editor: Editor::default(),
            editor_path: String::new(),
            terminal: Terminal::default(),
            terminal_path: String::new(),
            compare: Compare::default(),
            compare_path: String::new(),
            conflict_path: String::new(),
            conflict_args: "{merged}".into(),
        }
    }
}

impl Settings {
    pub fn scope(&self) -> crate::git::Scope {
        crate::git::Scope {
            count: self.page,
            ..Default::default()
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn git_program(&self) -> &str {
        if self.git_path.is_empty() {
            "git"
        } else {
            &self.git_path
        }
    }

    pub fn load(file: &Path) -> Result<Self, String> {
        let data = match std::fs::read_to_string(file) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.to_string()),
        };
        let settings: Self =
            toml::from_str(data.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
        settings.validate()?;
        Ok(settings)
    }

    pub fn validate(&self) -> Result<(), String> {
        if !matches!(self.context, 1 | 3 | 5 | 10 | 20)
            || !matches!(self.page, 100 | 200 | 500 | 1000)
            || !matches!(self.fetch_minutes, 0 | 5 | 10 | 30 | 60)
            || !matches!(self.cached_tabs, 0 | 1 | 3 | 5 | 10)
            || !matches!(self.preload_mib, 16 | 32 | 64 | 128 | 256)
        {
            return Err("差异或性能设置超出可选范围。".into());
        }
        for (name, path) in self.programs() {
            if !Path::new(path).is_absolute()
                || (cfg!(windows) && !path.to_lowercase().ends_with(".exe"))
            {
                return Err(format!("请为{name}指定可执行文件的完整路径。"));
            }
        }
        if !self.conflict_path.is_empty() && !self.conflict_args.contains("{merged}") {
            return Err("冲突工具参数需包含 {merged}，用于写回工作区文件。".into());
        }
        Ok(())
    }

    pub fn programs(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [
            ("Git", self.git_path.as_str(), !self.git_path.is_empty()),
            ("编辑器", &self.editor_path, self.editor == Editor::Custom),
            (
                "终端",
                &self.terminal_path,
                self.terminal == Terminal::Custom,
            ),
            (
                "差异工具",
                &self.compare_path,
                self.compare == Compare::Custom,
            ),
            (
                "冲突工具",
                &self.conflict_path,
                !self.conflict_path.is_empty(),
            ),
        ]
        .into_iter()
        .filter_map(|(name, path, enabled)| enabled.then_some((name, path)))
    }
}
