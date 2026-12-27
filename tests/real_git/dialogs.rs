use super::*;

fn origin(tmp: &Fixture, g: &Git) -> Git {
    let remote = tmp.0.join("remote.git");
    g.read(&[
        "init",
        "-q",
        "--bare",
        "-b",
        "main",
        remote.to_str().unwrap(),
    ])
    .unwrap();
    g.read(&["remote", "add", "origin", remote.to_str().unwrap()])
        .unwrap();
    Git::new(remote)
}

#[test]
fn push_maps_local_branches_and_sets_only_requested_upstreams() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let remote = origin(&tmp, &g);
    change(&g, "first", "base");
    g.read(&["branch", "feature"]).unwrap();
    g.read(&["tag", "v1"]).unwrap();
    change(&g, "second", "new");
    let repo = g.load(Scope::default()).unwrap();
    let row = |name: &str, dst: &str, track| PushBranch {
        local: repo
            .refs
            .iter()
            .find(|r| r.name == name && r.group == 0)
            .unwrap()
            .clone(),
        destination: dst.into(),
        track,
        lease: None,
    };
    let action = |branches| Action::Push {
        remote: repo.urls[0].clone(),
        branches,
        tags: true,
    };
    assert!(
        g.execute(
            repo.current(),
            &action(vec![
                row("feature", "same", false),
                row("main", "same", true)
            ])
        )
        .is_err()
    );
    act(
        &g,
        action(vec![
            row("feature", "review/task", false),
            row("main", "dev", true),
        ]),
    );
    assert_eq!(
        remote.text(&["rev-parse", "review/task"]).unwrap(),
        g.text(&["rev-parse", "feature"]).unwrap()
    );
    assert_eq!(
        remote.text(&["rev-parse", "dev"]).unwrap(),
        repo.current().oid
    );
    assert_eq!(
        remote.text(&["rev-parse", "v1"]).unwrap(),
        g.text(&["rev-parse", "v1"]).unwrap()
    );
    assert_eq!(g.status().unwrap().upstream, "origin/dev");
    assert!(
        g.text(&["config", "--local", "--get", "branch.feature.remote"])
            .is_err()
    );
    g.read(&["tag", "v2"]).unwrap();
    act(&g, action(vec![]));
    assert!(remote.text(&["rev-parse", "--verify", "v2"]).is_ok());
    assert!(remote.text(&["rev-parse", "--verify", "main"]).is_err());
}

#[test]
fn forced_push_rejects_an_unseen_remote_update() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let remote = origin(&tmp, &g);
    change(&g, "a", "base");
    g.read(&["branch", "old"]).unwrap();
    change(&g, "a", "ahead");
    g.read(&["push", "origin", "main"]).unwrap();
    let repo = g.load(Scope::default()).unwrap();
    let local = repo.refs.iter().find(|r| r.name == "old").unwrap().clone();
    let push = Action::Push {
        remote: repo.urls[0].clone(),
        tags: false,
        branches: vec![PushBranch {
            local: local.clone(),
            destination: "main".into(),
            track: false,
            lease: Some(repo.current().oid.clone()),
        }],
    };
    change(&g, "a", "unseen");
    g.read(&["push", "origin", "main"]).unwrap();
    assert!(g.execute(&g.status().unwrap().head, &push).is_err());
    assert_eq!(
        remote.text(&["rev-parse", "main"]).unwrap(),
        g.status().unwrap().head.oid
    );
    remote
        .read(&["update-ref", "refs/heads/main", &repo.current().oid])
        .unwrap();
    act(&g, push);
    assert_eq!(remote.text(&["rev-parse", "main"]).unwrap(), local.oid);
}

#[test]
fn pull_respects_no_commit_no_ff_and_log() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let remote = tmp.init("other");
    change(&remote, "a", "base");
    g.read(&["remote", "add", "origin", remote.root.to_str().unwrap()])
        .unwrap();
    g.read(&["fetch", "origin"]).unwrap();
    g.read(&["switch", "-C", "main", "origin/main"]).unwrap();
    change(&remote, "b", "incoming");
    g.read(&["fetch", "origin"]).unwrap();
    let repo = g.load(Scope::default()).unwrap();
    assert_eq!(repo.status.behind, 1);
    act(
        &g,
        Action::Pull {
            remote: repo.urls[0].clone(),
            branch: "main".into(),
            options: PullOptions {
                mode: PullMode::Merge,
                no_ff: true,
                log: true,
                commit: false,
            },
        },
    );
    let after = g.status().unwrap();
    assert_eq!(after.head.oid, repo.current().oid);
    assert!(after.head.merge.is_some());
    assert!(
        fs::read_to_string(g.root.join(".git/MERGE_MSG"))
            .unwrap()
            .contains("incoming")
    );
    assert_eq!(after.staged[0].path, "b");
}

#[test]
fn branch_revision_checkout_and_safe_delete() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "a", "base");
    let base = g.status().unwrap().head.oid;
    change(&g, "a", "new");
    act(
        &g,
        Action::CreateBranch {
            branch: "preview".into(),
            revision: "HEAD~1".into(),
            checkout: false,
        },
    );
    assert_eq!(g.status().unwrap().head.branch, "main");
    let target = reference(&g, "refs/heads/preview");
    assert_eq!(target.oid, base);
    act(&g, Action::DeleteBranch(target));
    act(
        &g,
        Action::CreateBranch {
            branch: "test".into(),
            revision: base,
            checkout: true,
        },
    );
    change(&g, "b", "other");
    let local = reference(&g, "refs/heads/test");
    let remove = Action::DeleteBranch(local.clone());
    assert!(g.execute(&g.status().unwrap().head, &remove).is_err());
    switch(&g, "main", false);
    assert!(g.execute(&g.status().unwrap().head, &remove).is_err());
    assert_eq!(reference(&g, "refs/heads/test"), local);
}

#[test]
fn repository_settings_validate_and_round_trip_without_changing_global_identity() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let mut config = g.repository_config().unwrap();
    config.identity.name = "本地作者".into();
    config.remotes.push(RemoteEdit {
        original: None,
        name: "origin".into(),
        url: tmp.0.to_string_lossy().into_owned(),
    });
    act(&g, Action::Configure(Box::new(config)));
    assert_eq!(g.identity(true).unwrap().name, "本地作者");
    let mut config = g.repository_config().unwrap();
    assert_eq!(config.remotes[0].name, "origin");
    config.remotes[0].name = "backup".into();
    config.remotes[0].url = "git@example.invalid:demo.git".into();
    act(&g, Action::Configure(Box::new(config)));
    assert_eq!(
        g.text(&["remote", "get-url", "backup"]).unwrap(),
        "git@example.invalid:demo.git"
    );
    let mut config = g.repository_config().unwrap();
    config.remotes.clear();
    let action = Action::Configure(Box::new(config));
    g.read(&[
        "remote",
        "set-url",
        "backup",
        "https://user:secret@example.invalid/test.git",
    ])
    .unwrap();
    assert!(g.execute(&g.status().unwrap().head, &action).is_err());
    let mut config = g.repository_config().unwrap();
    assert!(!config.remotes[0].url.contains("secret"));
    config.remotes.clear();
    act(&g, Action::Configure(Box::new(config)));
    assert!(g.text(&["remote"]).unwrap().is_empty());
}

#[test]
fn discard_checks_every_version_and_reset_preserves_untracked() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "a [1]", "base");
    change(&g, "b", "base");
    write(&g, "a [1]", "staged");
    write(&g, "new", "staged");
    stage(&g, true);
    write(&g, "a [1]", "work");
    fs::remove_file(g.root.join("b")).unwrap();
    write(&g, "c", "untracked");
    write(&g, "keep", "keep");
    let status = g.status().unwrap();
    let selected: Vec<_> = status
        .work
        .iter()
        .filter(|f| f.path != "keep")
        .cloned()
        .collect();
    let batch = || {
        Action::DiscardBatch(Box::new(
            g.prepare_batch(&status, &selected, false).unwrap(),
        ))
    };
    let original = batch();
    write(&g, "c", "changed");
    assert!(g.execute(&status.head, &original).is_err());
    assert!(!g.root.join("b").exists());
    assert_eq!(fs::read_to_string(g.root.join("a [1]")).unwrap(), "work");
    act(&g, batch());
    assert!(!g.root.join("c").exists());
    assert!(g.root.join("b").exists());
    assert_eq!(fs::read_to_string(g.root.join("a [1]")).unwrap(), "staged");
    write(&g, "b", "work");
    let status = g.status().unwrap();
    let reset = g.prepare_batch(&status, &[], true).unwrap();
    act(&g, Action::DiscardBatch(Box::new(reset)));
    assert_eq!(fs::read_to_string(g.root.join("a [1]")).unwrap(), "base");
    assert_eq!(fs::read_to_string(g.root.join("b")).unwrap(), "base");
    assert!(!g.root.join("new").exists());
    assert_eq!(g.status().unwrap().work.len(), 1);
    assert!(g.root.join("keep").exists());
}
