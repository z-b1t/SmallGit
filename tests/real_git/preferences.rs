use super::*;
use smallgit::settings::Settings;
use std::sync::Arc;

#[test]
fn global_identity_uses_separate_config() {
    // Only the child process sees an overridden global file. No shared environment mutation.
    let tmp = Fixture::new();
    if std::env::var_os("SMALLGIT_TEST_CONFIG_DIR").is_none() {
        let result = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "preferences::global_identity_uses_separate_config",
            ])
            .env("SMALLGIT_TEST_CONFIG_DIR", &tmp.0)
            .env("GIT_CONFIG_GLOBAL", tmp.0.join("identity-test.gitconfig"))
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
        assert!(tmp.0.join("identity-test.gitconfig").is_file());
        return;
    }
    let dir = PathBuf::from(std::env::var_os("SMALLGIT_TEST_CONFIG_DIR").unwrap());
    let temp = std::env::temp_dir();
    #[cfg(target_os = "macos")]
    let temp = temp.canonicalize().unwrap();
    assert!(dir.starts_with(temp));
    let file = dir.join("identity-test.gitconfig");
    assert_eq!(
        PathBuf::from(std::env::var_os("GIT_CONFIG_GLOBAL").unwrap()),
        file
    );
    assert!(!file.exists());
    let g = tmp.repo();
    let local = g.identity(true).unwrap();
    assert_eq!(g.identity(false).unwrap(), Identity::default());
    let id = Identity {
        name: "全局".into(),
        email: "all@example.invalid".into(),
    };
    g.update_identity(false, &Identity::default(), &id).unwrap();
    assert_eq!(g.identity(false).unwrap(), id);
    assert_eq!(g.identity(true).unwrap(), local);
}

#[test]
fn pull_rebase_keeps_downloaded_target_and_local_edits() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "local", "base");
    let other = tmp.init("remote");
    other
        .read(&["fetch", g.root.to_str().unwrap(), "main"])
        .unwrap();
    other.read(&["switch", "-C", "main", "FETCH_HEAD"]).unwrap();
    change(&other, "incoming", "first");
    g.read(&["remote", "add", "origin", other.root.to_str().unwrap()])
        .unwrap();
    write(&g, "local", "unsaved");
    let repo = g.load(Scope::default()).unwrap();
    let action = Action::Pull {
        remote: repo.urls[0].clone(),
        branch: "main".into(),
        options: PullOptions::new(PullMode::Rebase),
    };
    let pull = g.start_action(repo.current(), &action).unwrap().unwrap();
    assert_eq!(g.status().unwrap().head, *repo.current());
    change(&other, "incoming", "second");
    g.read(&["fetch", "origin", "main"]).unwrap();
    g.apply_pull(pull).unwrap();
    assert_eq!(fs::read_to_string(g.root.join("local")).unwrap(), "unsaved");
    assert_eq!(
        fs::read_to_string(g.root.join("incoming")).unwrap(),
        "first"
    );
    let pull = g
        .start_action(&g.status().unwrap().head, &action)
        .unwrap()
        .unwrap();
    g.read(&["switch", "-c", "elsewhere"]).unwrap();
    assert!(g.apply_pull(pull).is_err());
    assert_eq!(
        fs::read_to_string(g.root.join("incoming")).unwrap(),
        "first"
    );
}

#[test]
fn pull_rebase_conflicts_keep_index_available_for_resolution() {
    let tmp = Fixture::new();
    let mut g = tmp.repo();
    change(&g, "file", "base");
    let other = tmp.init("remote");
    other
        .read(&["fetch", g.root.to_str().unwrap(), "main"])
        .unwrap();
    other.read(&["switch", "-C", "main", "FETCH_HEAD"]).unwrap();
    change(&other, "file", "incoming");
    change(&g, "file", "local");
    g.read(&["remote", "add", "origin", other.root.to_str().unwrap()])
        .unwrap();
    Arc::make_mut(&mut g.settings).pull = PullMode::Rebase;
    let pull = Action::Remote {
        kind: Network::Pull,
        remote: "origin".into(),
        branch: "main".into(),
    };
    assert!(g.execute(&g.status().unwrap().head, &pull).is_err());
    let status = g.status().unwrap();
    assert!(status.head.rebasing);
    assert_eq!(status.conflicts, 1);
    for (op, expected) in [
        (ConflictOp::Ours, "incoming"),
        (ConflictOp::Theirs, "local"),
    ] {
        let plan = g.prepare_conflict(&status, "file", op).unwrap();
        act(&g, Action::Conflict(Box::new(plan)));
        assert_eq!(g.text(&["show", ":file"]).unwrap(), expected);
        let undo = g
            .prepare_conflict(&g.status().unwrap(), "file", ConflictOp::Unresolve)
            .unwrap();
        act(&g, Action::Conflict(Box::new(undo)));
        assert_eq!(g.status().unwrap().unmerged, status.unmerged);
    }
    write(&g, "file", "resolved");
    act(
        &g,
        Action::Stage {
            file: Some(status.work[0].clone()),
            add: true,
        },
    );
    let status = g.status().unwrap();
    assert_eq!(status.conflicts, 0);
    assert!(
        g.execute(
            &status.head,
            &Action::Commit {
                options: Default::default(),
                message: "unexpected".into(),
                index: status.index
            }
        )
        .is_err()
    );
    g.read(&["rebase", "--abort"]).unwrap();
    assert!(!g.status().unwrap().head.rebasing);
}

#[test]
fn local_identity_updates_are_scoped_and_detect_concurrent_edits() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let before = g.identity(true).unwrap();
    let next = Identity {
        name: "另一位用户".into(),
        email: "other@example.invalid".into(),
    };
    g.update_identity(true, &before, &next).unwrap();
    assert!(
        g.load(Scope::default())
            .unwrap()
            .author
            .contains("另一位用户")
    );
    assert!(
        g.update_identity(true, &before, &Identity::default())
            .is_err()
    );
    assert_eq!(g.identity(true).unwrap(), next);
    g.update_identity(true, &next, &Identity::default())
        .unwrap();
    assert_eq!(g.identity(true).unwrap(), Identity::default());
}

#[test]
fn settings_round_trip_and_invalid_git_never_falls_back_to_path() {
    let tmp = Fixture::new();
    let file = tmp.0.join("settings.toml");
    let v = Settings {
        template: "中文\n\n「说明」".into(),
        git_path: tmp.0.join("no such git.exe").display().to_string(),
        context: 20,
        ..Default::default()
    };
    fs::write(&file, toml::to_string(&v).unwrap()).unwrap();
    assert_eq!(Settings::load(&file).unwrap(), v);
    let g = Git::configured(tmp.repo().root, Arc::new(v));
    assert!(g.version().is_err());
    assert!(g.status().is_err());
    fs::write(&file, "page = 0").unwrap();
    assert!(Settings::load(&file).is_err());
    fs::write(&file, "context = 5").unwrap();
    let settings = Settings::load(&file).unwrap();
    assert_eq!(settings.page, PAGE);
    assert_eq!(settings.context, 5);
}

#[test]
fn filtered_patches_never_apply_and_context_affects_hunks() {
    let tmp = Fixture::new();
    let mut g = tmp.repo();
    let text = (0..40).map(|n| format!("line {n}\n")).collect::<String>();
    change(&g, "file", &text);
    let spaces = text.replace("line 9\n", "line     9\n");
    write(&g, "file", &spaces);
    let f = &g.status().unwrap().work[0];
    assert_eq!(g.patch(&Source::Work, f).unwrap().adds, 1);
    Arc::make_mut(&mut g.settings).ignore_space = true;
    assert!(g.patch(&Source::Work, f).unwrap().lines.is_empty());
    write(&g, "file", &spaces.replace("line 20\n", "changed\n"));
    let filtered = g.patch(&Source::Work, f).unwrap();
    assert_eq!(filtered.adds, 1);
    assert!(filtered.hunk(f, 1).is_none());
    Arc::make_mut(&mut g.settings).ignore_space = false;
    Arc::make_mut(&mut g.settings).context = 1;
    let small = g.patch(&Source::Work, f).unwrap();
    assert_eq!(small.headers.len(), 2);
    Arc::make_mut(&mut g.settings).context = 10;
    let large = g.patch(&Source::Work, f).unwrap();
    assert_eq!(large.headers.len(), 1);
    act(&g, Action::Hunk(HunkOp::Stage, large.hunk(f, 1).unwrap()));
    assert_eq!(g.status().unwrap().staged.len(), 1);
}

#[test]
fn force_merge_commit_even_when_fast_forward_is_possible() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "base", "start");
    switch(&g, "feature", true);
    change(&g, "file", "new");
    switch(&g, "main", false);
    let source = reference(&g, "refs/heads/feature");
    act(
        &g,
        Action::Merge {
            source,
            mode: MergeMode::NoFastForward,
        },
    );
    assert_eq!(g.load(Scope::default()).unwrap().log[0].parents.len(), 2);
}

#[test]
fn merge_and_rebase_pulls_override_global_fast_forward_policy() {
    for mode in [PullMode::Merge, PullMode::Rebase] {
        let tmp = Fixture::new();
        let mut g = tmp.repo();
        change(&g, "start", "initial");
        let other = tmp.init("remote");
        other
            .read(&["fetch", g.root.to_str().unwrap(), "main"])
            .unwrap();
        other.read(&["switch", "-C", "main", "FETCH_HEAD"]).unwrap();
        change(&other, "upstream", "from remote");
        change(&g, "local", "from local");
        g.read(&["remote", "add", "origin", other.root.to_str().unwrap()])
            .unwrap();
        g.read(&["config", "--local", "pull.ff", "only"]).unwrap();
        Arc::make_mut(&mut g.settings).pull = mode;
        act(
            &g,
            Action::Remote {
                kind: Network::Pull,
                remote: "origin".into(),
                branch: "main".into(),
            },
        );
        assert!(g.root.join("local").exists() && g.root.join("upstream").exists());
        let log = g.load(Scope::default()).unwrap().log;
        assert_eq!(
            log[0].parents.len(),
            if mode == PullMode::Merge { 2 } else { 1 }
        );
        if mode == PullMode::Rebase {
            assert_eq!(log[0].parents[0], other.status().unwrap().head.oid);
        }
    }
}
