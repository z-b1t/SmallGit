use super::*;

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
