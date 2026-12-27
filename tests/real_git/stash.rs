use super::*;

#[test]
fn stash_apply_preserves_stash_and_restores_index() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "base", "a\n");
    write(&g, "base", "staged\n");
    stage(&g, true);
    write(&g, "base", "work\n");
    write(&g, "新文件", "new\n");
    let before = g.status().unwrap();
    act(
        &g,
        Action::Stash {
            message: "保存草稿".into(),
            untracked: true,
        },
    );
    let after = g.status().unwrap();
    assert!(after.clean(), "{after:?} {:?}", g.text(&["stash", "list"]));
    let entry = g
        .load(Scope::default())
        .unwrap()
        .refs
        .into_iter()
        .find(|r| r.group == 3)
        .unwrap();
    assert!(entry.name.contains("保存草稿"));
    let apply = Action::ApplyStash {
        entry: entry.clone(),
        index: true,
    };
    act(&g, apply.clone());
    let later = g.status().unwrap();
    assert_eq!(later.index, before.index);
    assert_eq!(later.work, before.work);
    assert_eq!(fs::read_to_string(g.root.join("base")).unwrap(), "work\n");
    assert_eq!(fs::read_to_string(g.root.join("新文件")).unwrap(), "new\n");
    assert_eq!(reference(&g, &entry.key), entry);
    assert!(g.execute(&later.head, &apply).is_err());
    act(
        &g,
        Action::Stash {
            message: "另一个".into(),
            untracked: true,
        },
    );
    assert!(g.execute(&later.head, &apply).is_err());
    assert!(g.status().unwrap().clean());
}

#[test]
fn stash_leaves_untracked_files_and_refuses_to_overwrite_them() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "tracked", "base\n");
    write(&g, "tracked", "changed\n");
    write(&g, "new", "keep me\n");
    act(
        &g,
        Action::Stash {
            message: "tracked".into(),
            untracked: false,
        },
    );
    let restore = || {
        let entry = g
            .load(Scope::default())
            .unwrap()
            .refs
            .into_iter()
            .find(|r| r.group == 3)
            .unwrap();
        g.execute(
            &g.status().unwrap().head,
            &Action::ApplyStash {
                entry,
                index: false,
            },
        )
    };
    assert_eq!(fs::read_to_string(g.root.join("new")).unwrap(), "keep me\n");
    restore().unwrap();
    assert_eq!(
        fs::read_to_string(g.root.join("tracked")).unwrap(),
        "changed\n"
    );
    assert_eq!(fs::read_to_string(g.root.join("new")).unwrap(), "keep me\n");
    act(
        &g,
        Action::Stash {
            message: "all".into(),
            untracked: true,
        },
    );
    write(&g, "new", "more recent\n");
    assert!(restore().is_err());
    assert_eq!(
        fs::read_to_string(g.root.join("new")).unwrap(),
        "more recent\n"
    );
    assert!(g.text(&["stash", "list"]).unwrap().contains("all"));
}

#[test]
fn selected_stash_handles_literal_paths_and_leaves_other_files_alone() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "a [1]", "base\n");
    change(&g, "a 1", "base\n");
    write(&g, "a [1]", "selected\n");
    write(&g, "a 1", "keep\n");
    write(&g, "new", "untracked\n");
    write(&g, "other", "keep\n");
    let selected = g
        .status()
        .unwrap()
        .work
        .iter()
        .filter(|f| matches!(f.path.as_str(), "a [1]" | "new"))
        .cloned()
        .collect();
    act(
        &g,
        Action::StashWithOptions {
            message: "选择".into(),
            scope: StashScope::Selected(selected),
        },
    );
    assert_eq!(fs::read_to_string(g.root.join("a [1]")).unwrap(), "base\n");
    assert!(!g.root.join("new").exists());
    for other in ["a 1", "other"] {
        assert_eq!(fs::read_to_string(g.root.join(other)).unwrap(), "keep\n");
    }
    g.read(&["stash", "apply"]).unwrap();
    assert_eq!(
        fs::read_to_string(g.root.join("new")).unwrap(),
        "untracked\n"
    );
    assert_eq!(
        fs::read_to_string(g.root.join("a [1]")).unwrap(),
        "selected\n"
    );
}

#[test]
fn staged_stash_checks_index_and_keeps_unstaged_files() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "staged", "base\n");
    change(&g, "work", "base\n");
    write(&g, "staged", "change\n");
    stage(&g, true);
    write(&g, "work", "keep\n");
    let stash = || Action::StashWithOptions {
        message: String::new(),
        scope: StashScope::Staged(g.status().unwrap().index),
    };
    let stale = stash();
    write(&g, "staged", "new change\n");
    g.read(&["add", "staged"]).unwrap();
    assert!(g.execute(&g.status().unwrap().head, &stale).is_err());
    act(&g, stash());
    assert!(g.status().unwrap().staged.is_empty());
    assert_eq!(fs::read_to_string(g.root.join("staged")).unwrap(), "base\n");
    assert_eq!(fs::read_to_string(g.root.join("work")).unwrap(), "keep\n");
}

#[test]
fn stash_all_includes_ignored_files_and_can_keep_index() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, ".gitignore", "ignored\n");
    write(&g, "staged", "new\n");
    stage(&g, true);
    write(&g, "ignored", "cache\n");
    write(&g, "other", "draft\n");
    let index = g.status().unwrap().index;
    act(
        &g,
        Action::StashWithOptions {
            message: "全部".into(),
            scope: StashScope::Work {
                keep_index: true,
                untracked: false,
                all: true,
            },
        },
    );
    assert_eq!(g.status().unwrap().index, index);
    assert!(g.root.join("staged").is_file());
    assert!(!g.root.join("ignored").exists());
    assert!(!g.root.join("other").exists());
    assert_eq!(g.text(&["show", "stash@{0}^3:ignored"]).unwrap(), "cache");
    assert_eq!(g.text(&["show", "stash@{0}^3:other"]).unwrap(), "draft");
}

#[test]
fn stash_all_distinguishes_ignored_only_from_an_empty_worktree() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, ".gitignore", "ignored\n");
    let action = Action::StashWithOptions {
        message: "ignored only".into(),
        scope: StashScope::Work {
            keep_index: false,
            untracked: false,
            all: true,
        },
    };
    assert!(g.execute(&g.status().unwrap().head, &action).is_err());
    write(&g, "ignored", "hidden\n");
    act(&g, action);
    assert!(!g.root.join("ignored").exists());
    assert_eq!(g.text(&["show", "stash@{0}^3:ignored"]).unwrap(), "hidden");
}
