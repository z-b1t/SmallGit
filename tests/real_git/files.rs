use super::*;

#[test]
fn unborn_mixed_rename_and_binary() {
    let t = Fixture::new();
    let g = t.repo();
    assert!(g.load(Scope::default()).unwrap().log.is_empty());
    let name = "背包 [1].txt";
    write(&g, name, "one\n");
    let status = g.status().unwrap();
    assert_eq!(g.patch(&Source::Work, &status.work[0]).unwrap().adds, 1);
    stage(&g, true);
    assert_eq!(
        g.patch(&Source::Index, &g.status().unwrap().staged[0])
            .unwrap()
            .adds,
        1
    );
    stage(&g, false);
    assert_eq!(fs::read_to_string(g.root.join(name)).unwrap(), "one\n");
    stage(&g, true);
    commit(&g, "初始提交");
    let head = g.status().unwrap().head;
    let root = g.files(&head.oid, None).unwrap();
    assert_eq!(root[0].path, name);
    assert_eq!(
        g.patch(
            &Source::History {
                oid: head.oid.clone(),
                parent: None
            },
            &root[0]
        )
        .unwrap()
        .adds,
        1
    );
    write(&g, name, "two\n");
    write(&g, "背包 1.txt", "not selected");
    let f = g
        .status()
        .unwrap()
        .work
        .into_iter()
        .find(|x| x.path == name)
        .unwrap();
    act(
        &g,
        Action::Stage {
            file: Some(f),
            add: true,
        },
    );
    write(&g, name, "three\n");
    let s = g.status().unwrap();
    assert_eq!(s.staged.len(), 1);
    let w = s.work.iter().find(|x| x.path == name).unwrap();
    assert_eq!(
        g.patch(&Source::Work, w)
            .unwrap()
            .lines
            .last()
            .unwrap()
            .text,
        "three"
    );
    assert_eq!(
        g.patch(&Source::Index, &s.staged[0])
            .unwrap()
            .lines
            .last()
            .unwrap()
            .text,
        "two"
    );
    commit(&g, "仅暂存\n\n提交正文");
    assert_eq!(g.text(&["show", &format!("HEAD:{name}")]).unwrap(), "two");
    assert_eq!(fs::read_to_string(g.root.join(name)).unwrap(), "three\n");
    stage(&g, true);
    commit(&g, "全部");
    g.read(&["mv", "--", name, "重命名.txt"]).unwrap();
    let r = g.status().unwrap().staged.remove(0);
    assert_eq!(r.old.as_deref(), Some(name));
    act(
        &g,
        Action::Stage {
            file: Some(r),
            add: false,
        },
    );
    assert!(g.status().unwrap().staged.is_empty());
    assert!(g.root.join("重命名.txt").exists());
    fs::write(g.root.join("binary.bin"), [0, 1, 5, 8]).unwrap();
    let b = g
        .status()
        .unwrap()
        .work
        .into_iter()
        .find(|f| f.path == "binary.bin")
        .unwrap();
    assert!(g.patch(&Source::Work, &b).unwrap().note.contains("二进制"));
}

#[test]
fn discard_preserves_index_and_rejects_concurrent_edits() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let name = "道具 [1].txt";
    change(&g, name, "base\n");
    write(&g, name, "staged\n");
    stage(&g, true);
    write(&g, name, "working\n");
    let status = g.status().unwrap();
    let file = &status.work[0];
    let old = g.prepare_discard(file).unwrap();
    write(&g, name, "changed\n");
    assert!(g.execute(&status.head, &Action::Discard(old)).is_err());
    assert_eq!(fs::read_to_string(g.root.join(name)).unwrap(), "changed\n");
    let plan = g.prepare_discard(file).unwrap();
    write(&g, "道具 1.txt", "untouched\n");
    act(&g, Action::Discard(plan));
    assert_eq!(fs::read_to_string(g.root.join(name)).unwrap(), "staged\n");
    assert_eq!(
        fs::read_to_string(g.root.join("道具 1.txt")).unwrap(),
        "untouched\n"
    );
    let now = g.status().unwrap();
    assert_eq!(now.index, status.index);
    assert!(g.prepare_discard(&now.work[0]).is_err());
    fs::remove_file(g.root.join(name)).unwrap();
    let deleted = g
        .status()
        .unwrap()
        .work
        .into_iter()
        .find(|f| f.code == 'D')
        .unwrap();
    act(&g, Action::Discard(g.prepare_discard(&deleted).unwrap()));
    assert_eq!(fs::read_to_string(g.root.join(name)).unwrap(), "staged\n");
}

#[test]
fn partial_diff_actions_preserve_other_hunks_and_detect_edits() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let path = "脚本 [1].txt";
    let base: String = (0..26).map(|i| format!("line {i}\n")).collect();
    change(&g, path, &base);
    let first = base.replace("line 2\n", "\tfirst\nextra\n");
    let both = first.replace("line 22\n", "second\n");
    write(&g, path, &both);
    let hunk = |src: Source, n| {
        let s = g.status().unwrap();
        let file = if src == Source::Work {
            &s.work[0]
        } else {
            &s.staged[0]
        };
        g.patch(&src, file).unwrap().hunk(file, n).unwrap()
    };
    let old = hunk(Source::Work, 1);
    act(&g, Action::Hunk(HunkOp::Stage, hunk(Source::Work, 2)));
    let staged = g.text(&["show", &format!(":{path}")]).unwrap();
    assert!(staged.contains("second") && !staged.contains("first"));
    assert!(
        g.execute(
            &g.status().unwrap().head,
            &Action::Hunk(HunkOp::Discard, old)
        )
        .is_err()
    );
    act(&g, Action::Hunk(HunkOp::Unstage, hunk(Source::Index, 1)));
    assert!(g.status().unwrap().staged.is_empty());
    assert_eq!(fs::read_to_string(g.root.join(path)).unwrap(), both);
    act(&g, Action::Hunk(HunkOp::Discard, hunk(Source::Work, 2)));
    assert_eq!(fs::read_to_string(g.root.join(path)).unwrap(), first);
}

#[test]
fn batch_staging_and_message_only_amend() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    for name in ["a [1]", "a 1", "说明"] {
        write(&g, name, name);
    }
    let selected = g
        .status()
        .unwrap()
        .work
        .into_iter()
        .filter(|f| f.path != "a 1")
        .collect();
    act(
        &g,
        Action::StageMany {
            files: selected,
            add: true,
        },
    );
    let now = g.status().unwrap();
    assert_eq!(now.work.len(), 1);
    assert_eq!(now.work[0].path, "a 1");
    act(
        &g,
        Action::StageMany {
            files: now.staged,
            add: false,
        },
    );
    assert_eq!(g.status().unwrap().work.len(), 3);
    stage(&g, true);
    commit(&g, "第一次\n\n内容");
    let repo = g.load(Scope::default()).unwrap();
    assert_eq!(repo.recent_messages[0], "第一次\n\n内容");
    assert!(repo.author.contains("test@example.invalid"));
    act(
        &g,
        Action::Commit {
            message: "修改说明".into(),
            index: vec![],
            options: CommitOptions {
                amend: true,
                ..Default::default()
            },
        },
    );
    assert_eq!(g.text(&["rev-list", "--count", "HEAD"]).unwrap(), "1");
    assert_eq!(g.text(&["log", "-1", "--format=%s"]).unwrap(), "修改说明");
}
