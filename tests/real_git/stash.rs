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
