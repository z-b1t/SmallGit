use super::{Git, Identity, RemoteUrl, Result};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Submodule {
    pub(super) name: String,
    pub path: String,
    pub url: String,
    pub pending: usize,
    pub behind: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteEdit {
    pub original: Option<String>,
    pub name: String,
    pub url: String,
}

#[derive(Clone, Debug)]
pub struct RepositoryConfig {
    urls: Vec<RemoteUrl>,
    saved: Identity,
    pub remotes: Vec<RemoteEdit>,
    pub identity: Identity,
}

impl RepositoryConfig {
    pub fn validate(&self, edit: &RemoteEdit, replacing: Option<usize>) -> Result<()> {
        let name = &edit.name;
        if name.is_empty() || name.starts_with('-') || name.chars().any(char::is_whitespace) {
            return Err("请输入有效的远程名称。".into());
        }
        if self
            .remotes
            .iter()
            .enumerate()
            .any(|(i, item)| Some(i) != replacing && item.name == *name)
            || self
                .urls
                .iter()
                .any(|url| url.name == *name && edit.original.as_ref() != Some(name))
        {
            return Err("名称已被占用。如需复用移除的名称，请先保存。".into());
        }
        if !self
            .urls
            .iter()
            .any(|url| edit.original.as_ref() == Some(&url.name) && url.fetch == edit.url)
        {
            Git::validate_url(&edit.url)?;
        }
        Ok(())
    }
    pub fn removed(&self) -> impl Iterator<Item = &RemoteUrl> {
        self.urls.iter().filter(|url| {
            !self
                .remotes
                .iter()
                .any(|item| item.original.as_ref() == Some(&url.name))
        })
    }
}

impl Git {
    pub(super) fn submodules(&self) -> Result<Vec<Submodule>> {
        let mut modules = self.submodule_config()?;
        for module in &mut modules {
            let root = self.root.join(&module.path);
            if !root.join(".git").exists() {
                continue;
            }
            let child = Git {
                root,
                ..self.clone()
            };
            if let Ok(status) = child.summary() {
                module.pending = status.changes + status.untracked;
                module.behind = status.behind;
            }
        }
        Ok(modules)
    }

    fn submodule_config(&self) -> Result<Vec<Submodule>> {
        let file = self.root.join(".gitmodules");
        if !file.is_file() || file.is_symlink() {
            return Ok(Vec::new());
        }
        let config = self.text(&["config", "--file", ".gitmodules", "--null", "--list"])?;
        let mut modules = HashMap::<_, Submodule>::new();
        for (key, value) in config
            .split_terminator('\0')
            .filter_map(|s| s.split_once('\n'))
        {
            let (name, field) = match key
                .strip_prefix("submodule.")
                .and_then(|k| k.rsplit_once('.'))
            {
                Some(parts) => parts,
                None => continue,
            };
            let module = modules.entry(name).or_insert_with(|| Submodule {
                name: name.into(),
                ..Default::default()
            });
            match field {
                "path" => module.path = value.into(),
                "url" => {
                    let url = super::network::display_address(value);
                    if url == value {
                        module.url = url;
                    }
                }
                _ => {}
            }
        }
        let mut modules: Vec<_> = modules
            .into_values()
            .filter(|m| {
                !m.path.contains(['\\', ':'])
                    && !m
                        .path
                        .split('/')
                        .any(|part| matches!(part, "" | "." | ".."))
            })
            .collect();
        modules.sort_unstable_by(|a, b| a.path.split('/').cmp(b.path.split('/')));
        modules.dedup_by(|a, b| a.path == b.path);
        Ok(modules)
    }

    pub(super) fn check_submodule(&self, target: &Submodule) -> Result<()> {
        if !self
            .submodule_config()?
            .iter()
            .any(|m| m.name == target.name && m.path == target.path && m.url == target.url)
        {
            return Err("子模块配置已变化，请刷新后重试。".into());
        }
        let entry = self.text(&["ls-files", "--stage", "-z", "--", &target.path])?;
        if !entry.starts_with("160000 ") || !entry.ends_with(&format!(" 0\t{}\0", target.path)) {
            return Err("目标不是已跟踪的子模块，或存在未解决的冲突。".into());
        }
        Ok(())
    }

    pub fn repository_config(&self) -> Result<RepositoryConfig> {
        let urls = self.remote_urls()?;
        let saved = self.identity(true)?;
        Ok(RepositoryConfig {
            remotes: urls
                .iter()
                .map(|url| RemoteEdit {
                    original: Some(url.name.clone()),
                    name: url.name.clone(),
                    url: url.fetch.clone(),
                })
                .collect(),
            urls,
            identity: saved.clone(),
            saved,
        })
    }

    pub(super) fn configure(&self, config: &RepositoryConfig) -> Result<()> {
        if self.remote_urls()? != config.urls || self.identity(true)? != config.saved {
            return Err("仓库设置已在其他程序中更改，请重新打开后核对。".into());
        }
        let mut originals = HashSet::new();
        for (i, edit) in config.remotes.iter().enumerate() {
            config.validate(edit, Some(i))?;
            if let Some(name) = &edit.original
                && (!originals.insert(name) || !config.urls.iter().any(|url| url.name == *name))
            {
                return Err("原远程仓库无效。".into());
            }
            if edit.original.as_ref() != Some(&edit.name) {
                self.text(&[
                    "check-ref-format",
                    &format!("refs/remotes/{}/HEAD", edit.name),
                ])?;
            }
        }
        self.update_identity(true, &config.saved, &config.identity)?;
        // Git maintains fetch refspecs, remote-tracking refs and branch tracking on rename/remove.
        // Run removals last, after all validation and non-destructive changes.
        for edit in &config.remotes {
            let Some(name) = &edit.original else {
                self.write(&["remote", "add", "--", &edit.name, &edit.url], None)?;
                continue;
            };
            if name != &edit.name {
                self.write(&["remote", "rename", "--", name, &edit.name], None)?;
            }
            if config
                .urls
                .iter()
                .any(|url| url.name == *name && url.fetch != edit.url)
            {
                self.write(&["remote", "set-url", "--", &edit.name, &edit.url], None)?;
            }
        }
        for url in config.removed() {
            self.write(&["remote", "remove", "--", &url.name], None)?;
        }
        Ok(())
    }
}
