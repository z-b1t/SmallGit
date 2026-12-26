use super::*;

#[test]
fn branches_merge_history_and_stale_guard() {
    let t = Fixture::new();
    let g = t.repo();
    change(&g, "file", "base");
    let old = g.status().unwrap().head;
    switch(&g, "feature/ui", true);
    change(&g, "feat", "功能");
    switch(&g, "main", false);
    change(&g, "file", "next");
    assert!(
        g.execute(
            &old,
            &Action::Switch {
                branch: "feature/ui".into(),
                create: false
            }
        )
        .is_err()
    );
    g.read(&["merge", "--no-ff", "-m", "merge", "feature/ui"])
        .unwrap();
    g.read(&["tag", "v1"]).unwrap();
    let data = g.load(Scope::default()).unwrap();
    assert_eq!(data.log.len(), 4);
    assert_eq!(data.log[0].parents.len(), 2);
    assert_eq!(data.log[0].graph.edges.len(), 2);
    assert_eq!(data.log[0].labels.len(), 2);
    let top = &data.log[0];
    let files = g.files(&top.oid, Some(&top.parents[0])).unwrap();
    assert_eq!(files[0].path, "feat");
    let page = g
        .load(Scope {
            count: 2,
            ..Default::default()
        })
        .unwrap();
    assert!(page.more);
    assert_eq!(page.log[1].graph.edges, data.log[1].graph.edges);
    let feature = g
        .load(Scope {
            reference: Some("refs/heads/feature/ui".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(feature.log.len(), 2);
    write(&g, "file", "other");
    stage(&g, true);
    let s = g.status().unwrap();
    write(&g, "file", "other2");
    stage(&g, true);
    assert!(
        g.execute(
            &s.head,
            &Action::Commit {
                options: Default::default(),
                message: "bad".into(),
                index: s.index
            }
        )
        .is_err()
    );
    assert_eq!(g.status().unwrap().head, s.head);
}

#[test]
fn detached_worktree_and_conflict_are_separate() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "story.txt", "base\n");
    let other = tmp.0.join("linked");
    g.read(&[
        "worktree",
        "add",
        "--detach",
        other.to_str().unwrap(),
        "HEAD",
    ])
    .unwrap();
    let linked = Git::new(other);
    assert!(linked.root.join(".git").is_file());
    let data = linked.load(Scope::default()).unwrap();
    assert!(data.current().branch.is_empty());
    assert_eq!(data.log.len(), 1);
    switch(&g, "feature", true);
    change(&g, "story.txt", "feature\n");
    switch(&g, "main", false);
    change(&g, "story.txt", "main\n");
    assert!(g.read(&["merge", "--no-edit", "feature"]).is_err());
    let status = g.status().unwrap();
    assert_eq!(status.conflicts, 1);
    assert_eq!(status.work[0].code, 'U');
    assert!(
        g.patch(&Source::Work, &status.work[0])
            .unwrap()
            .note
            .contains("冲突")
    );
    assert!(
        g.execute(
            &status.head,
            &Action::Stage {
                file: None,
                add: true
            }
        )
        .is_err()
    );
    assert!(linked.status().unwrap().work.is_empty());
    assert_eq!(
        fs::read_to_string(linked.root.join("story.txt")).unwrap(),
        "base\n"
    );
}

#[test]
fn merge_diverged_branches_and_guard_changed_source() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "base", "base");
    let base = g.status().unwrap().head.oid;
    switch(&g, "feat", true);
    change(&g, "new", "v1");
    let first = reference(&g, "refs/heads/feat");
    change(&g, "new", "v2");
    switch(&g, "main", false);
    change(&g, "other", "main");
    let head = g.status().unwrap().head;
    assert!(
        g.execute(
            &head,
            &Action::Merge {
                source: first,
                mode: MergeMode::PreferFastForward
            }
        )
        .is_err()
    );
    let source = reference(&g, "refs/heads/feat");
    assert!(
        g.execute(
            &head,
            &Action::Merge {
                source: source.clone(),
                mode: MergeMode::FastForwardOnly
            }
        )
        .is_err()
    );
    assert_eq!(g.status().unwrap().head, head);
    act(
        &g,
        Action::Merge {
            source,
            mode: MergeMode::PreferFastForward,
        },
    );
    assert_eq!(g.load(Scope::default()).unwrap().log[0].parents.len(), 2);
    let merged = g.status().unwrap().head.oid;
    act(
        &g,
        Action::BranchAt {
            branch: "from-base".into(),
            oid: base.clone(),
        },
    );
    assert_eq!(g.status().unwrap().head.oid, base);
    g.read(&["update-ref", "refs/remotes/origin/main", &merged])
        .unwrap();
    let source = reference(&g, "refs/remotes/origin/main");
    write(&g, "untracked", "local");
    assert!(
        g.execute(
            &g.status().unwrap().head,
            &Action::Merge {
                source: source.clone(),
                mode: MergeMode::FastForwardOnly
            }
        )
        .is_err()
    );
    fs::remove_file(g.root.join("untracked")).unwrap();
    act(
        &g,
        Action::Merge {
            source,
            mode: MergeMode::FastForwardOnly,
        },
    );
    assert_eq!(g.status().unwrap().head.oid, merged);
}

#[test]
fn abort_conflict_and_finish_merge_with_ours() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "data", "base\n");
    switch(&g, "feature", true);
    change(&g, "data", "theirs\n");
    switch(&g, "main", false);
    change(&g, "data", "ours\n");
    let head = g.status().unwrap().head;
    let merge = Action::Merge {
        source: reference(&g, "refs/heads/feature"),
        mode: MergeMode::PreferFastForward,
    };
    assert!(
        g.execute(&head, &merge)
            .unwrap_err()
            .contains("合并尚未完成")
    );
    let conflict = g.status().unwrap();
    assert_eq!(conflict.conflicts, 1);
    assert!(conflict.head.merge.is_some());
    assert!(g.execute(&head, &Action::AbortMerge).is_err());
    act(&g, Action::AbortMerge);
    assert_eq!(g.status().unwrap().head, head);
    assert_eq!(fs::read_to_string(g.root.join("data")).unwrap(), "ours\n");
    assert!(g.execute(&head, &merge).is_err());
    write(&g, "data", "ours\n");
    act(
        &g,
        Action::Stage {
            file: Some(g.status().unwrap().work.remove(0)),
            add: true,
        },
    );
    assert!(g.status().unwrap().staged.is_empty());
    commit(&g, "保持原有内容");
    assert!(g.status().unwrap().clean());
    assert_eq!(g.load(Scope::default()).unwrap().log[0].parents.len(), 2);
}

#[test]
fn switch_paths_preserve_ignored_local_files() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "config.local", "tracked");
    change(&g, ".gitignore", "config.local\n");
    let target = reference(&g, "refs/heads/main");
    switch(&g, "other", true);
    g.read(&["rm", "config.local"]).unwrap();
    commit(&g, "delete");
    write(&g, "config.local", "private");
    let s = g.status().unwrap();
    assert!(s.clean());
    for action in [
        Action::Switch {
            branch: "main".into(),
            create: false,
        },
        Action::BranchAt {
            branch: "from-main".into(),
            oid: target.oid.clone(),
        },
        Action::Checkout(target),
    ] {
        assert!(g.execute(&s.head, &action).is_err());
        assert_eq!(fs::read(g.root.join("config.local")).unwrap(), b"private");
        assert_eq!(g.status().unwrap().head, s.head);
    }
}
