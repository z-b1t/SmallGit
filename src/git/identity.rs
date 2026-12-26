use super::{Git, Result};

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub email: String,
}

impl Git {
    pub fn version(&self) -> Result<String> {
        let version = self.text(&["--version"])?;
        if !version.starts_with("git version ") {
            return Err("所选程序未返回有效的 Git 版本。".into());
        }
        Ok(version)
    }

    pub fn identity(&self, local: bool) -> Result<Identity> {
        // Read only the keys we can edit, excluding settings inherited from includes.
        let scope = if local { "--local" } else { "--global" };
        let output = self.run(
            &[
                "config",
                scope,
                "--no-includes",
                "-z",
                "--get-regexp",
                r"^user\.(name|email)$",
            ],
            None,
            64 * 1024,
            true,
        )?;
        let mut id = Identity::default();
        for record in std::str::from_utf8(&output)
            .map_err(|_| "Git 身份不是 UTF-8 编码")?
            .split_terminator('\0')
        {
            let (key, value) = record.split_once('\n').ok_or("无法解析 Git 身份")?;
            let field = match key {
                "user.name" => &mut id.name,
                "user.email" => &mut id.email,
                _ => continue,
            };
            if !field.is_empty() {
                return Err(format!("检测到多个 {key}，请先在 Git 中整理重复配置。"));
            }
            *field = value.to_owned();
        }
        Ok(id)
    }

    pub fn update_identity(&self, local: bool, old: &Identity, new: &Identity) -> Result<()> {
        if old == new {
            return Ok(());
        }
        if [&new.name, &new.email]
            .iter()
            .any(|s| s.trim() != **s || s.contains(['<', '>']) || s.chars().any(char::is_control))
        {
            return Err("请去掉身份中的首尾空格、尖括号或换行。".into());
        }
        if local {
            let root = self.text(&["rev-parse", "--show-toplevel"])?;
            if std::fs::canonicalize(root).map_err(|e| e.to_string())?
                != self.root.canonicalize().map_err(|e| e.to_string())?
            {
                return Err("仓库目录已改变，已停止写入身份。".into());
            }
        }
        if &self.identity(local)? != old {
            return Err("Git 身份已在其他程序中修改，请重新打开设置。".into());
        }
        let scope = if local { "--local" } else { "--global" };
        let write = |key: &str, value: &str| {
            if value.is_empty() {
                self.read(&["config", scope, "--unset", key])
            } else {
                self.read(&["config", scope, key, value])
            }
        };
        if old.name != new.name {
            write("user.name", &new.name)?;
        }
        if old.email != new.email
            && let Err(e) = write("user.email", &new.email)
        {
            if old.name != new.name && write("user.name", &old.name).is_err() {
                return Err(format!("{e}。未能恢复用户名，请重新检查 Git 配置。"));
            }
            return Err(e);
        }
        Ok(())
    }
}
