use super::{Git, PullMode, Reference, Result, Status};
use std::collections::HashSet;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteUrl {
    pub name: String,
    pub fetch: String,
    pub push: String,
    pub(super) masked_fetch: bool,
    pub(super) masked_push: bool,
}

pub(super) fn remote_branch<'a>(
    urls: &'a [RemoteUrl],
    target: &'a Reference,
) -> Option<(&'a RemoteUrl, &'a str)> {
    if target.group != 2 || target.key.strip_prefix("refs/remotes/")? != target.name {
        return None;
    }
    // Both remote and branch names may contain slashes. Never guess between two owners.
    let mut matches = urls.iter().filter_map(|url| {
        let branch = target.name.strip_prefix(&url.name)?.strip_prefix('/')?;
        Some((url, branch))
    });
    let (remote, branch) = matches.next()?;
    (matches.next().is_none() && !remote.name.starts_with('-') && !branch.is_empty())
        .then_some((remote, branch))
}

pub(super) fn display_address(url: &str) -> String {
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

pub struct FetchedPull {
    head: super::Head,
    oid: String,
    options: PullOptions,
}

impl FetchedPull {
    pub fn label(&self) -> &'static str {
        match self.options.mode {
            PullMode::FastForwardOnly => "快进本地分支",
            PullMode::Merge => "合并到本地分支",
            PullMode::Rebase => "对本地分支变基",
        }
    }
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
                remote.masked_fetch = remote.fetch != url;
            } else if let Some(url) = value.strip_suffix(" (push)") {
                if !remote.push.is_empty() {
                    remote.push.push_str(" · ");
                }
                let display = display_address(url);
                remote.masked_push |= display != url;
                remote.push.push_str(&display);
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

    fn check_tracking_ref(&self, target: &Reference) -> Result<()> {
        if target.group != 2
            || target.key.strip_prefix("refs/remotes/") != Some(&target.name)
            || !matches!(target.oid.len(), 40 | 64)
            || !target.oid.bytes().all(|b| b.is_ascii_hexdigit())
            || self.text(&[
                "for-each-ref",
                "--format=%(refname)%00%(objectname)%00%(objecttype)%00%(symref)",
                "--",
                &target.key,
            ])? != format!("{}\0{}\0commit\0", target.key, target.oid)
        {
            return Err("远程跟踪分支已变化，请刷新后重试。".into());
        }
        Ok(())
    }

    pub fn check_comparison(&self, head: &super::Head, target: &Reference) -> Result<()> {
        if self.history_head()? != *head {
            return Err("当前 HEAD 已变化，请刷新后重新对比。".into());
        }
        self.check_tracking_ref(target)
    }

    pub(super) fn delete_remote(&self, remote: &RemoteUrl, target: &Reference) -> Result<()> {
        let urls = self.remote_urls()?;
        let (current, branch) = remote_branch(&urls, target)
            .filter(|(url, _)| *url == remote)
            .ok_or("无法确认远程仓库或地址已变化，请刷新后重试。")?;
        self.branch_name(branch)?;
        let name = &current.name;
        let dst = format!("refs/heads/{branch}");
        // A custom fetch mapping can refer to a different source, or cause push
        // to remove a local branch when Git updates its tracking ref.
        let key = format!("remote.{name}.fetch");
        let mappings = self.text(&["config", "--null", "--get-regexp", r"^remote\..*\.fetch$"])?;
        let mut verified = false;
        for entry in mappings.split_terminator('\0') {
            let (source, spec) = entry.split_once('\n').ok_or("无法解析远程分支映射。")?;
            if source == key {
                let spec = spec.strip_prefix('+').unwrap_or(spec);
                if verified
                    || (spec != format!("refs/heads/*:refs/remotes/{name}/*")
                        && spec != format!("{dst}:{}", target.key))
                {
                    return Err("无法确认远程分支映射，请检查获取规则。".into());
                }
                verified = true;
            } else if let Some((_, dest)) = spec.split_once(':')
                && (dest == target.key
                    || dest.split_once('*').is_some_and(|(prefix, suffix)| {
                        target.key.starts_with(prefix) && target.key.ends_with(suffix)
                    }))
            {
                return Err("多个远程仓库映射到同一跟踪分支，已停止删除。".into());
            }
        }
        if !verified
            || self.text(&[
                "config",
                "--type=bool",
                "--default=false",
                "--get",
                &format!("remote.{name}.mirror"),
            ])? != "false"
        {
            return Err("无法确认远程分支映射，请检查获取规则和镜像设置。".into());
        }
        // Compare complete effective URLs, including Git URL rewrites. Never
        // treat a masked display string or a list of push URLs as an identity.
        let expected = format!("{}\n", current.fetch);
        if current.masked_fetch
            || current.masked_push
            || current.fetch.is_empty()
            || current.fetch != current.push
            || self.read(&["remote", "get-url", "--all", "--", name])? != expected.as_bytes()
            || self.read(&["remote", "get-url", "--push", "--all", "--", name])?
                != expected.as_bytes()
        {
            return Err("删除要求唯一且可核实的远程地址，获取和推送地址必须相同。".into());
        }
        self.check_tracking_ref(target)?;
        self.write(
            &[
                "push",
                "--no-force",
                "--no-follow-tags",
                "--recurse-submodules=no",
                &format!("--force-with-lease={dst}:{}", target.oid),
                "--",
                name,
                &format!(":{dst}"),
            ],
            None,
        )
    }

    pub fn branch_status(&self, branch: &str) -> Result<Status> {
        let branches = self.text(&[
            "for-each-ref",
            "--format=%(HEAD)%(refname:strip=2)%00%(objectname)%00%(upstream:short)",
            &format!("refs/heads/{branch}"),
        ])?;
        let current = match branches.lines().find_map(|line| line.strip_prefix('*')) {
            Some(current) => current,
            // Detached and unborn HEAD have no current branch in for-each-ref.
            None => return self.preflight(&["--untracked-files=no", "--ignore-submodules=all"]),
        };
        let mut fields = current.split('\0');
        let mut status = Status::default();
        status.head.branch = fields.next().unwrap().into();
        status.head.oid = fields.next().unwrap().into();
        status.upstream = fields.next().unwrap().into();
        self.read_markers(&mut status.head)?;
        Ok(status)
    }

    pub(super) fn pull_status(&self, mode: PullMode, branch: &str) -> Result<Status> {
        if mode != PullMode::Rebase {
            return self.preflight(&["--untracked-files=normal"]);
        }
        std::thread::scope(|threads| {
            let conflicts = threads.spawn(|| self.read(&["ls-files", "--unmerged", "-z"]));
            let mut status = self.branch_status(branch)?;
            let entries = conflicts.join().map_err(|_| "读取冲突失败")??;
            status.conflicts = usize::from(!entries.is_empty());
            Ok(status)
        })
    }

    pub(super) fn fetch_pull(
        &self,
        now: &Status,
        remote: &str,
        branch: &str,
        options: PullOptions,
    ) -> Result<FetchedPull> {
        if let Some(reason) = now.merge_blocker(options.mode) {
            return Err(reason.into());
        }
        self.branch_name(branch)?;
        self.write(
            &["fetch", "--", remote, &format!("refs/heads/{branch}")],
            None,
        )?;
        // A later fetch can replace FETCH_HEAD while the UI switches phases.
        Ok(FetchedPull {
            head: now.head.clone(),
            oid: self.text(&["rev-parse", "--verify", "FETCH_HEAD^{commit}"])?,
            options,
        })
    }

    pub fn apply_pull(&self, pull: FetchedPull) -> Result<Option<Status>> {
        let now = self.pull_status(pull.options.mode, &pull.head.branch)?;
        if now.head != pull.head {
            return Err("下载期间分支或 HEAD 已变化，已停止拉取。".into());
        }
        let options = pull.options;
        if let Some(reason) = now.merge_blocker(options.mode) {
            return Err(reason.into());
        }
        let mut args = Vec::new();
        match options.mode {
            PullMode::FastForwardOnly => args.extend(["merge", "--ff-only", "--no-autostash"]),
            PullMode::Rebase => args.extend(["rebase", "--autostash"]),
            PullMode::Merge => args.extend([
                "merge",
                "--no-autostash",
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
        args.extend(["--", &pull.oid]);
        self.write(&args, None)?;
        if options.mode != PullMode::Rebase {
            return Ok(None);
        }
        let status = self.status()?;
        if status.conflicts > 0 {
            return Err(
                "拉取已完成，自动恢复本地修改时发生冲突。请解决冲突，原修改保留在贮藏中。".into(),
            );
        }
        Ok(Some(status))
    }

    pub(super) fn push_branches(
        &self,
        remote: &RemoteUrl,
        branches: &[PushBranch],
        tags: bool,
    ) -> Result<()> {
        if branches.is_empty() && !tags {
            return Err("请选择要推送的分支或标签。".into());
        }
        let refs = std::thread::scope(|threads| {
            let remote = threads.spawn(|| self.check_remote(remote));
            let refs = threads.spawn(|| match branches.is_empty() {
                true => Ok(Vec::new()),
                false => self.read_refs(&["refs/heads"]),
            });
            for row in branches {
                self.branch_name(&row.destination)?;
            }
            remote.join().map_err(|_| "读取远程仓库失败")??;
            refs.join().map_err(|_| "读取本地分支失败")?
        })?;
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
