use super::*;

#[test]
fn submodule_url_and_removal_use_the_selected_path() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let source = tmp.init("source");
    change(&source, "data", "initial");
    let path = "assets/配置 [1]";
    g.read(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "--name",
        "config.shared",
        "--",
        source.root.to_str().unwrap(),
        path,
    ])
    .unwrap();
    commit(&g, "add submodule");
    let repo = g.load(Scope::default()).unwrap();
    assert!(repo.status.clean());
    assert_eq!(repo.submodules.len(), 1);
    let target = &repo.submodules[0];
    assert_eq!(target.path, path);
    let child = Git::new(g.root.join(path));
    let url = "https://example.invalid/new.git";
    act(
        &g,
        Action::SetSubmoduleUrl {
            target: target.clone(),
            url: url.into(),
        },
    );
    assert_eq!(child.text(&["remote", "get-url", "origin"]).unwrap(), url);
    assert_eq!(
        g.text(&["config", "submodule.config.shared.url"]).unwrap(),
        url
    );
    stage(&g, true);
    commit(&g, "update url");
    let current = g.load(Scope::default()).unwrap();
    assert_eq!(current.submodules[0].url, url);
    assert!(
        g.execute(current.current(), &Action::DeleteSubmodule(target.clone()))
            .is_err()
    );
    let remove = Action::DeleteSubmodule(current.submodules[0].clone());
    write(&child, "data", "local change");
    assert!(g.execute(current.current(), &remove).is_err());
    assert_eq!(
        fs::read_to_string(child.root.join("data")).unwrap(),
        "local change"
    );
    write(&child, "data", "initial");
    act(&g, remove);
    let updated = g.load(Scope::default()).unwrap();
    assert!(updated.submodules.is_empty());
    assert!(!child.root.exists());
    assert!(
        updated
            .status
            .staged
            .iter()
            .any(|f| f.path == path && f.code == 'D')
    );
    assert!(
        updated
            .status
            .staged
            .iter()
            .any(|f| f.path == ".gitmodules")
    );
    assert!(source.root.join("data").exists());
}

#[test]
fn local_remote_fast_forward_and_reject_divergence() {
    let t = Fixture::new();
    let a = t.repo();
    let b = t.init("clone");
    let bare = t.0.join("remote.git");
    assert!(
        Command::new("git")
            .args(["init", "-q", "--bare", "-b", "main"])
            .arg(&bare)
            .status()
            .unwrap()
            .success()
    );
    for g in [&a, &b] {
        g.read(&["remote", "add", "origin", bare.to_str().unwrap()])
            .unwrap();
    }
    let remote = |g: &Git, kind: Network| {
        g.execute(
            &g.status().unwrap().head,
            &Action::Remote {
                kind,
                remote: "origin".into(),
                branch: "main".into(),
            },
        )
    };
    change(&a, "a", "a");
    remote(&a, Network::Push).unwrap();
    remote(&b, Network::Fetch).unwrap();
    b.read(&["switch", "-C", "main", "origin/main"]).unwrap();
    change(&b, "b", "b");
    remote(&b, Network::Push).unwrap();
    remote(&a, Network::Pull).unwrap();
    assert!(a.root.join("b").exists());
    change(&a, "aa", "aa");
    change(&b, "bb", "bb");
    remote(&b, Network::Push).unwrap();
    let before = a.status().unwrap().head;
    assert!(remote(&a, Network::Push).is_err());
    assert!(remote(&a, Network::Pull).is_err());
    assert_eq!(before, a.status().unwrap().head);
}

#[test]
fn clone_local_bare_and_reject_unsafe_input() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "readme", "demo");
    let bare = tmp.0.join("测试.git");
    g.read(&["clone", "--bare", ".", bare.to_str().unwrap()])
        .unwrap();
    let dst = tmp.0.join("副本 1");
    for invalid in [
        "--upload-pack=bad",
        "ext::bad",
        "https://user:token@example.invalid/a.git",
        "git://example.invalid/a",
    ] {
        assert!(Git::default().clone_into(invalid, &dst).is_err());
    }
    assert!(!dst.exists());
    let copy = Git::default()
        .clone_into(bare.to_str().unwrap(), &dst)
        .unwrap();
    assert_eq!(copy.current(), &g.status().unwrap().head);
    assert_eq!(copy.remotes, ["origin"]);
    assert!(
        Git::default()
            .clone_into(bare.to_str().unwrap(), &dst)
            .is_err()
    );
    assert_eq!(fs::read_to_string(dst.join("readme")).unwrap(), "demo");
}

#[test]
fn remote_checkout_tracks_without_overwriting_names() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "base", "base");
    g.read(&["remote", "add", "origin", tmp.0.to_str().unwrap()])
        .unwrap();
    for name in ["feature/gui", "main"] {
        g.read(&["update-ref", &format!("refs/remotes/origin/{name}"), "HEAD"])
            .unwrap();
    }
    let target = reference(&g, "refs/remotes/origin/feature/gui");
    act(&g, Action::Checkout(target.clone()));
    assert_eq!(g.status().unwrap().upstream, "origin/feature/gui");
    switch(&g, "main", false);
    act(&g, Action::Checkout(target));
    assert_eq!(g.status().unwrap().head.branch, "feature/gui");
    let clash = reference(&g, "refs/remotes/origin/main");
    assert!(
        g.execute(&g.status().unwrap().head, &Action::Checkout(clash))
            .is_err()
    );
    assert_eq!(g.status().unwrap().head.branch, "feature/gui");
}

const FEATURE: &str = "refs/heads/feature/ui";
const TRACKING: &str = "refs/remotes/team/feature/ui";

fn remote_pair(tmp: &Fixture) -> (Git, Git) {
    let g = tmp.repo();
    change(&g, "a", "base");
    g.read(&["branch", "feature/ui"]).unwrap();
    let bare = tmp.0.join("team.git");
    let path = bare.to_str().unwrap();
    g.read(&["clone", "--bare", ".", path]).unwrap();
    g.read(&["remote", "add", "team", path]).unwrap();
    g.read(&["fetch", "team"]).unwrap();
    (g, Git::new(bare))
}

fn deletion(g: &Git) -> Action {
    let repo = g.load(Scope::default()).unwrap();
    let target = repo.refs.iter().find(|r| r.key == TRACKING).unwrap();
    let (remote, branch) = repo.remote_branch(target).unwrap();
    assert_eq!((remote.name.as_str(), branch), ("team", "feature/ui"));
    Action::DeleteRemote {
        remote: remote.clone(),
        target: target.clone(),
    }
}

#[test]
fn remote_delete_only_selected_head_and_preserve_local_branch_and_tag() {
    let tmp = Fixture::new();
    let (g, bare) = remote_pair(&tmp);
    bare.read(&["tag", "feature/ui", "HEAD"]).unwrap();
    g.read(&["remote", "add", "origin", bare.root.to_str().unwrap()])
        .unwrap();
    g.read(&["fetch", "origin"]).unwrap();
    g.read(&["config", "remote.team.push", ":refs/heads/main"])
        .unwrap();
    let before = g.status().unwrap().head;
    act(&g, deletion(&g));
    assert!(bare.text(&["rev-parse", "--verify", FEATURE]).is_err());
    assert!(g.text(&["rev-parse", "--verify", TRACKING]).is_err());
    for (repo, key) in [
        (&g, FEATURE),
        (&g, "refs/remotes/origin/feature/ui"),
        (&bare, "refs/heads/main"),
        (&bare, "refs/tags/feature/ui"),
    ] {
        assert_eq!(
            repo.text(&["rev-parse", "--verify", key]).unwrap(),
            before.oid
        );
    }
    assert_eq!(g.status().unwrap().head, before);
}

#[test]
fn remote_delete_checks_lease_and_local_snapshot_independently() {
    let tmp = Fixture::new();
    let (g, bare) = remote_pair(&tmp);
    let delete = deletion(&g);
    let old = g.text(&["rev-parse", TRACKING]).unwrap();
    change(&g, "a", "new");
    let head = g.status().unwrap().head;
    // Advance only the server, leaving the local tracking ref untouched.
    bare.read(&[
        "fetch",
        g.root.to_str().unwrap(),
        &format!("main:{FEATURE}"),
    ])
    .unwrap();
    let error = g.execute(&head, &delete).unwrap_err();
    assert!(error.contains("stale info"), "{error}");
    assert_eq!(g.text(&["rev-parse", TRACKING]).unwrap(), old);
    assert_eq!(bare.text(&["rev-parse", FEATURE]).unwrap(), head.oid);

    g.read(&["fetch", "team"]).unwrap();
    bare.read(&["update-ref", FEATURE, &old]).unwrap();
    assert!(
        g.execute(&head, &delete)
            .unwrap_err()
            .contains("跟踪分支已变化")
    );
    assert_eq!(bare.text(&["rev-parse", FEATURE]).unwrap(), old);
}

#[test]
fn remote_delete_rejects_changed_or_ambiguous_destinations() {
    let tmp = Fixture::new();
    let (g, bare) = remote_pair(&tmp);
    let other = tmp.0.join("other.git");
    let first = bare.root.to_str().unwrap();
    let second = other.to_str().unwrap();
    g.read(&["clone", "--bare", ".", second]).unwrap();
    let head = g.status().unwrap().head;
    let refuse = |action| {
        assert!(g.execute(&head, &action).is_err());
        for path in [first, second] {
            assert_eq!(
                g.text(&["-C", path, "rev-parse", FEATURE]).unwrap(),
                head.oid
            );
        }
    };
    let stale = deletion(&g);
    g.read(&["remote", "set-url", "team", second]).unwrap();
    refuse(stale);
    g.read(&["remote", "set-url", "--push", "team", first])
        .unwrap();
    refuse(deletion(&g));
    g.read(&["remote", "set-url", "--add", "--push", "team", second])
        .unwrap();
    refuse(deletion(&g));
    g.read(&["config", "--unset-all", "remote.team.pushurl"])
        .unwrap();
    g.read(&[
        "config",
        "remote.team.fetch",
        "+refs/heads/main:refs/remotes/team/feature/ui",
    ])
    .unwrap();
    refuse(deletion(&g));
    g.read(&[
        "config",
        "remote.team.fetch",
        "+refs/heads/*:refs/remotes/team/*",
    ])
    .unwrap();
    // A second remote can write into the same tracking namespace via a custom refspec.
    g.read(&["remote", "add", "other", first]).unwrap();
    g.read(&[
        "config",
        "remote.other.fetch",
        "+refs/heads/main:refs/remotes/team/feature/ui",
    ])
    .unwrap();
    refuse(deletion(&g));
    g.read(&[
        "config",
        "remote.other.fetch",
        "+refs/heads/*:refs/remotes/other/*",
    ])
    .unwrap();
    let ambiguous = deletion(&g);
    // Newer Git rejects overlapping names in remote add, but config can contain them.
    g.read(&["config", "remote.team/feature.url", first])
        .unwrap();
    refuse(ambiguous);
    let repo = g.load(Scope::default()).unwrap();
    assert!(
        repo.remote_branch(repo.refs.iter().find(|r| r.key == TRACKING).unwrap())
            .is_none()
    );
}

#[test]
fn remote_pull_request_uses_selected_fetch_url_and_encodes_branch() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "readme", "base");
    g.read(&[
        "remote",
        "add",
        "origin",
        "https://github.com/example/base.git",
    ])
    .unwrap();
    g.read(&["remote", "add", "team", "git@github.com:example/fork.git"])
        .unwrap();
    g.read(&[
        "remote",
        "set-url",
        "--push",
        "team",
        "git@github.com:example/other.git",
    ])
    .unwrap();
    let key = "refs/remotes/team/fix/中#+%&";
    g.read(&["update-ref", key, "HEAD"]).unwrap();
    let target = reference(&g, key);
    let url = || g.load(Scope::default()).unwrap().pull_request_url(&target);
    let expected = "https://github.com/example/fork/compare/fix/%E4%B8%AD%23%2B%25%26?expand=1";
    assert_eq!(url().as_deref(), Some(expected));
    for (address, valid) in [
        ("ssh://git@github.com/example/fork.git", true),
        ("https://github.com/example/fork", true),
        ("https://github.com.example.invalid/example/fork", false),
        ("https://github.com/../fork.git", false),
        ("https://github.com/example/fork?x=1", false),
        ("https://example.invalid/example/fork", false),
    ] {
        g.read(&["remote", "set-url", "team", address]).unwrap();
        assert_eq!(url().as_deref(), valid.then_some(expected));
    }
}
