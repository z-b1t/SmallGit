use super::{Git, PullMode, Reference, Result, Status};
use std::collections::HashSet;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteUrl {
    pub name: String,
    pub fetch: String,
    pub push: String,
}

fn display_address(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let host = rest.split('/').next().unwrap_or_default();
    if let Some((user, _)) = host.rsplit_once('@')
        && (scheme != "ssh" || user.contains(':'))
    {
        return format!("{scheme}://***@{}", &rest[user.len() + 1..]);
    }
    format!("{scheme}://{rest}")
}

#[derive(Clone, Copy, Debug)]
pub struct PullOptions {
    pub mode: PullMode,
    pub commit: bool,
    pub log: bool,
    pub no_ff: bool,
}

impl PullOptions {
    pub fn new(mode: PullMode) -> Self {
        Self {
            mode,
            commit: true,
            log: false,
            no_ff: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PushBranch {
    pub local: Reference,
    pub destination: String,
    pub track: bool,
    // A force push is valid only for the remote tip the user reviewed.
    pub lease: Option<String>,
}

impl Git {
    pub(super) fn remote_urls(&self) -> Result<Vec<RemoteUrl>> {
        let mut urls = Vec::<RemoteUrl>::new();
        for line in self.text(&["remote", "-v"])?.lines() {
            let Some((name, value)) = line.split_once('\t') else {
                continue;
            };
            if urls.last().is_none_or(|r| r.name != name) {
                urls.push(RemoteUrl {
                    name: name.into(),
                    ..Default::default()
                });
            }
            let remote = urls.last_mut().unwrap();
            if let Some(url) = value.strip_suffix(" (fetch)") {
                remote.fetch = display_address(url);
            } else if let Some(url) = value.strip_suffix(" (push)") {
                if !remote.push.is_empty() {
                    remote.push.push_str(" · ");
                }
                remote.push.push_str(&display_address(url));
            }
        }
        Ok(urls)
    }

    pub(super) fn check_remote(&self, remote: &RemoteUrl) -> Result<()> {
        if remote.name.starts_with('-') || !self.remote_urls()?.contains(remote) {
            return Err("远程仓库地址已变化，请刷新后确认。".into());
        }
        Ok(())
    }

    pub(super) fn pull(
        &self,
        now: &Status,
        remote: &str,
        branch: &str,
        options: PullOptions,
    ) -> Result<()> {
        if let Some(reason) = now.merge_blocker() {
            return Err(reason.into());
        }
        self.branch_name(branch)?;
        let mut args = vec!["pull", "--no-autostash"];
        match options.mode {
            PullMode::FastForwardOnly => args.extend(["--ff-only", "--no-rebase"]),
            PullMode::Rebase => args.extend(["--ff", "--rebase"]),
            PullMode::Merge => args.extend([
                "--no-rebase",
                "--no-edit",
                if options.no_ff { "--no-ff" } else { "--ff" },
                if options.commit {
                    "--commit"
                } else {
                    "--no-commit"
                },
                if options.log { "--log" } else { "--no-log" },
            ]),
        }
        let target = format!("refs/heads/{branch}");
        args.extend(["--", remote, &target]);
        self.write(&args, None)
    }

    pub(super) fn push_branches(
        &self,
        remote: &RemoteUrl,
        branches: &[PushBranch],
        tags: bool,
    ) -> Result<()> {
        self.check_remote(remote)?;
        if branches.is_empty() && !tags {
            return Err("请选择要推送的分支或标签。".into());
        }
        let refs = self.refs()?;
        let mut destinations = HashSet::new();
        let mut args = vec!["push", "--no-force", "--no-follow-tags"];
        if tags {
            args.push("--tags");
        }
        let mut leases = Vec::new();
        let mut specs = Vec::new();
        for row in branches {
            if row.local.group != 0 || !refs.contains(&row.local) {
                return Err(format!(
                    "本地分支「{}」已变化，请刷新后重试。",
                    row.local.name
                ));
            }
            self.branch_name(&row.destination)?;
            if !destinations.insert(&row.destination) {
                return Err("不能将多个分支推送到同一目标。".into());
            }
            let target = format!("refs/heads/{}", row.destination);
            if let Some(oid) = &row.lease {
                if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err("无法核实远程分支版本，请先获取。".into());
                }
                leases.push(format!("--force-with-lease={target}:{oid}"));
            }
            specs.push(format!("{}:{target}", row.local.key));
        }
        let track_all = !branches.is_empty() && branches.iter().all(|row| row.track);
        if track_all {
            args.push("--set-upstream");
        }
        args.extend(leases.iter().map(String::as_str));
        args.extend(["--", &remote.name]);
        args.extend(specs.iter().map(String::as_str));
        self.write(&args, None)?;
        // --set-upstream applies to every refspec. Mixed choices must be applied separately.
        if !track_all {
            for row in branches.iter().filter(|row| row.track) {
                let upstream = format!(
                    "--set-upstream-to=refs/remotes/{}/{}",
                    remote.name, row.destination
                );
                self.write(&["branch", &upstream, "--", &row.local.name], None)
                    .map_err(|err| {
                        format!("已推送，但未能设置「{}」的上游。{err}", row.local.name)
                    })?;
            }
        }
        Ok(())
    }
}
