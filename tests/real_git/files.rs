use super::*;

#[test]
fn reverse_history_preserves_the_index_later_commits_and_unrelated_edits() {
    let t = Fixture::new();
    let g = t.repo();
    let path = "回滚 [1].txt";
    let base = (1..=40).map(|i| format!("row {i}\n")).collect::<String>();
    change(&g, path, &base);
    let parent = g.text(&["rev-parse", "HEAD"]).unwrap();
    let first = base.replace("row 2\n", "inserted\nfirst\n");
    let both = first.replace("row 35\n", "last\n");
    change(&g, path, &both);
    let oid = g.text(&["rev-parse", "HEAD"]).unwrap();
    let file = g.files(&oid, Some(&parent)).unwrap().remove(0);
    let source = Source::History {
        oid,
        parent: Some(parent),
    };
    let reverse = |hunk| Action::Reverse {
        source: source.clone(),
        file: file.clone(),
        hunk,
    };
    let later = both.replace("row 12\n", "later\n");
    change(&g, path, &later);
    let staged = later.replace("row 18\n", "staged\n");
    write(&g, path, &staged);
    stage(&g, true);
    let work = staged.replace("row 25\n", "local\n");
    write(&g, path, &work);
    let head = g.status().unwrap().head;
    let read = || fs::read_to_string(g.root.join(path)).unwrap();
    act(&g, reverse(Some(2)));
    let one = work.replace("last\n", "row 35\n");
    assert_eq!(read(), one);
    assert!(g.execute(&head, &reverse(None)).is_err());
    assert_eq!(read(), one);
    write(&g, path, &work);
    act(&g, reverse(None));
    assert_eq!(read(), one.replace("inserted\nfirst\n", "row 2\n"));
    assert_eq!(
        g.read(&["show", &format!(":{path}")]).unwrap(),
        staged.as_bytes()
    );
    assert_eq!(g.status().unwrap().head, head);
}

#[test]
fn reverse_whole_file_handles_binary_renames_and_root_commits() {
    let t = Fixture::new();
    let g = t.repo();
    let bytes = b"abc\0xyz";
    fs::write(g.root.join("before.bin"), bytes).unwrap();
    stage(&g, true);
    commit(&g, "add");
    let base = g.status().unwrap().head.oid;
    g.read(&["mv", "before.bin", "after.bin"]).unwrap();
    commit(&g, "rename");
    let oid = g.status().unwrap().head.oid;
    let reverse = |oid: String, parent: Option<String>| Action::Reverse {
        file: g.files(&oid, parent.as_deref()).unwrap().remove(0),
        source: Source::History { oid, parent },
        hunk: None,
    };
    act(&g, reverse(oid, Some(base.clone())));
    assert_eq!(fs::read(g.root.join("before.bin")).unwrap(), bytes);
    assert!(!g.root.join("after.bin").exists());
    stage(&g, true);
    act(&g, reverse(base, None));
    assert!(!g.root.join("before.bin").exists());
    assert_eq!(g.read(&["show", ":before.bin"]).unwrap(), bytes);
}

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
    act(
        &g,
        Action::Discard(g.prepare_discard(&now.work[0]).unwrap()),
    );
    assert!(!g.root.join("道具 1.txt").exists());
    assert_eq!(g.status().unwrap().index, status.index);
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
fn remove_staged_add_checks_worktree_and_keeps_other_files() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    write(&g, "new[1]", "staged");
    write(&g, "new1", "keep");
    stage(&g, true);
    let status = g.status().unwrap();
    let file = status.staged.iter().find(|f| f.path == "new[1]").unwrap();
    let plan = g.prepare_discard(file).unwrap();
    write(&g, "new[1]", "edited");
    assert!(g.execute(&status.head, &Action::Discard(plan)).is_err());
    assert_eq!(fs::read_to_string(g.root.join("new[1]")).unwrap(), "edited");
    act(&g, Action::Discard(g.prepare_discard(file).unwrap()));
    assert!(!g.root.join("new[1]").exists());
    let now = g.status().unwrap();
    assert!(now.work.is_empty());
    assert_eq!(now.staged.len(), 1);
    assert_eq!(now.staged[0].path, "new1");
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
            index: Default::default(),
            options: CommitOptions {
                amend: true,
                ..Default::default()
            },
        },
    );
    assert_eq!(g.text(&["rev-list", "--count", "HEAD"]).unwrap(), "1");
    assert_eq!(g.text(&["log", "-1", "--format=%s"]).unwrap(), "修改说明");
}

#[test]
fn whole_text_hunks_handle_add_and_delete_without_losing_local_edits() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let name = "新文件 [demo].txt";
    let file = g.root.join(name);
    let hunk = |src: Source| {
        let status = g.status().unwrap();
        let f = if src == Source::Work {
            &status.work[0]
        } else {
            &status.staged[0]
        };
        g.patch(&src, f).unwrap().hunk(f, 1).unwrap()
    };
    write(&g, name, "第一行\n第二行");
    let new = hunk(Source::Work);
    assert!(
        g.execute(
            &g.status().unwrap().head,
            &Action::Hunk(HunkOp::Discard, new.clone())
        )
        .is_err()
    );
    assert!(file.is_file());
    act(&g, Action::Hunk(HunkOp::Stage, new));
    let added = hunk(Source::Index);
    write(&g, name, "继续编辑\n");
    act(&g, Action::Hunk(HunkOp::Unstage, added));
    assert!(g.status().unwrap().staged.is_empty());
    assert_eq!(fs::read_to_string(&file).unwrap(), "继续编辑\n");
    let old = hunk(Source::Work);
    write(&g, name, "第一行\n第二行");
    assert!(
        g.execute(&g.status().unwrap().head, &Action::Hunk(HunkOp::Stage, old))
            .is_err()
    );
    stage(&g, true);
    commit(&g, "新文件");
    fs::remove_file(&file).unwrap();
    let deleted = hunk(Source::Work);
    assert!(deleted.label().contains("1–2"));
    act(&g, Action::Hunk(HunkOp::Stage, deleted));
    assert_eq!(g.status().unwrap().staged[0].code, 'D');
    act(&g, Action::Hunk(HunkOp::Unstage, hunk(Source::Index)));
    assert!(!file.exists());
    act(&g, Action::Hunk(HunkOp::Discard, hunk(Source::Work)));
    assert_eq!(fs::read_to_string(&file).unwrap(), "第一行\n第二行");
    assert!(g.status().unwrap().clean());
}

#[test]
fn repeated_context_targets_the_selected_hunk_after_earlier_insertions() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let path = "repeat.txt";
    let region = "start\none\ntwo\nthree\nvalue\nfour\nfive\nsix\nend\n";
    let preface = "heading\n".repeat(10);
    let prefix = "new text\n".repeat(9);
    let edited = region.replace("value", "edited");
    let base = format!("{preface}{edited}{region}{region}");
    let expected = format!("{preface}{edited}{edited}{region}");
    change(&g, path, &base);
    write(&g, path, &format!("{prefix}{expected}"));
    let pick = |src: Source| {
        let s = g.status().unwrap();
        let f = if src == Source::Work {
            &s.work[0]
        } else {
            &s.staged[0]
        };
        let patch = g.patch(&src, f).unwrap();
        assert_eq!(patch.headers.len(), 2);
        patch.hunk(f, 2).unwrap()
    };
    act(&g, Action::Hunk(HunkOp::Stage, pick(Source::Work)));
    assert_eq!(
        g.read(&["show", ":repeat.txt"]).unwrap(),
        expected.as_bytes()
    );
    stage(&g, true);
    act(&g, Action::Hunk(HunkOp::Unstage, pick(Source::Index)));
    assert_eq!(
        g.read(&["show", ":repeat.txt"]).unwrap(),
        format!("{prefix}{base}").as_bytes()
    );
    stage(&g, false);
    act(&g, Action::Hunk(HunkOp::Discard, pick(Source::Work)));
    assert_eq!(
        fs::read_to_string(g.root.join(path)).unwrap(),
        format!("{prefix}{base}")
    );
}

#[test]
fn indexed_batch_rejects_changed_rename_and_keeps_the_index_intact() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "before", "rename");
    g.read(&["mv", "before", "after"]).unwrap();
    for i in 0..8 {
        write(&g, &format!("file {i}"), "new file");
    }
    let work = g.status().unwrap().work;
    act(
        &g,
        Action::StageMany {
            files: work,
            add: true,
        },
    );
    let status = g.status().unwrap();
    assert_eq!(status.staged.len(), 9);
    let mut changed = status.staged.clone();
    let renamed = changed.iter_mut().find(|f| f.code == 'R').unwrap();
    renamed.old = Some("other".into());
    assert!(
        g.execute(
            &status.head,
            &Action::StageMany {
                files: changed,
                add: false
            }
        )
        .is_err()
    );
    assert_eq!(g.status().unwrap().index, status.index);
    act(
        &g,
        Action::StageMany {
            files: status.staged,
            add: false,
        },
    );
    assert!(g.status().unwrap().staged.is_empty());
    assert!(g.root.join("after").is_file());
}

#[test]
fn oversized_preview_returns_a_note_and_does_not_affect_following_commands() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    write(&g, "large", &"0123456789abcdef\n".repeat(200_000));
    let file = g.status().unwrap().work.remove(0);
    let patch = g.patch(&Source::Work, &file).unwrap();
    assert!(patch.note.contains("2 MiB"));
    assert!(patch.lines.is_empty());
    assert_eq!(g.status().unwrap().work, [file]);
}

#[test]
fn directory_replacements_never_include_unselected_paths() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "a", "old");
    fs::remove_file(g.root.join("a")).unwrap();
    fs::create_dir(g.root.join("a")).unwrap();
    write(&g, "a/other", "new");
    let s = g.status().unwrap();
    for f in &s.work {
        assert!(
            g.execute(
                &s.head,
                &Action::Stage {
                    file: Some(f.clone()),
                    add: true
                }
            )
            .is_err()
        );
        assert!(
            g.execute(
                &s.head,
                &Action::StageMany {
                    files: vec![f.clone()],
                    add: true
                }
            )
            .is_err()
        );
    }
    assert!(g.status().unwrap().staged.is_empty());
    act(
        &g,
        Action::StageMany {
            files: s.work,
            add: true,
        },
    );
    let s = g.status().unwrap();
    assert_eq!(s.staged.len(), 2);
    for f in &s.staged {
        assert!(
            g.execute(
                &s.head,
                &Action::Stage {
                    file: Some(f.clone()),
                    add: false
                }
            )
            .is_err()
        );
    }
    assert_eq!(g.status().unwrap().index, s.index);
    act(
        &g,
        Action::StageMany {
            files: s.staged,
            add: false,
        },
    );
    assert!(g.status().unwrap().staged.is_empty());
}

#[test]
fn commit_with_large_summary_is_reported_as_success() {
    use std::fmt::Write;
    let tmp = Fixture::new();
    let g = tmp.repo();
    let hash = String::from_utf8(
        g.run(&["hash-object", "-w", "--stdin"], Some(b"x"), 128, false)
            .unwrap(),
    )
    .unwrap();
    let mut input = String::new();
    for i in 0..12_000 {
        writeln!(input,"100644 {}\tAssets/Characters/Animations/VeryLongNameForTesting/AnimationClip_{i:06}.prefab.meta",hash.trim()).unwrap();
    }
    g.run(
        &["update-index", "--index-info"],
        Some(input.as_bytes()),
        1024,
        false,
    )
    .unwrap();
    commit(&g, "bulk");
    assert_eq!(g.text(&["log", "-1", "--format=%s"]).unwrap(), "bulk");
    assert!(g.status().unwrap().staged.is_empty());
}

#[test]
fn preview_checks_both_versions_including_deleted_files() {
    let t = Fixture::new();
    let g = t.repo();
    let name = "大 文件 [1].txt";
    let check = |source, file: &File| {
        let p = g.patch(&source, file).unwrap();
        assert!(p.note.contains("8 MiB"), "{}", p.note);
        assert!(p.lines.is_empty());
    };
    fs::write(g.root.join(name), vec![b'a'; 8 * 1024 * 1024 + 1]).unwrap();
    check(Source::Work, &g.status().unwrap().work[0]);
    stage(&g, true);
    check(Source::Index, &g.status().unwrap().staged[0]);
    commit(&g, "big");
    let first = g.status().unwrap().head.oid;
    check(
        Source::History {
            oid: first.clone(),
            parent: None,
        },
        &g.files(&first, None).unwrap()[0],
    );
    write(&g, name, "tiny");
    check(Source::Work, &g.status().unwrap().work[0]);
    fs::remove_file(g.root.join(name)).unwrap();
    check(Source::Work, &g.status().unwrap().work[0]);
    stage(&g, true);
    check(Source::Index, &g.status().unwrap().staged[0]);
    commit(&g, "delete");
    let last = g.status().unwrap().head.oid;
    check(
        Source::History {
            oid: last.clone(),
            parent: Some(first.clone()),
        },
        &g.files(&last, Some(&first)).unwrap()[0],
    );
}

#[test]
fn summary_counts_each_path_once_and_budget_never_installs_partial_results() {
    let t = Fixture::new();
    let g = t.repo();
    change(&g, "original", "initial\n");
    g.read(&["mv", "original", "renamed"]).unwrap();
    write(&g, "renamed", "edited after staging\n");
    write(&g, "additional", "new");
    let s = g.summary().unwrap();
    assert_eq!((s.changes, s.untracked), (1, 1));
    assert_eq!(s, StatusSummary::from_status(&g.status().unwrap()));
    assert_eq!(
        g.load_bounded(|_| Scope::default(), 128).unwrap_err(),
        PRELOAD_FULL
    );
    let repo = g.load(Scope::default()).unwrap();
    assert_eq!(repo.status.work.len(), 2);
    assert_eq!(repo.status.staged.len(), 1);
    assert!(repo.log[0].matches(&regex::Regex::new("^测试$").unwrap()));
    assert!(repo.log[0].matches(&regex::Regex::new("^initial$").unwrap()));
}

#[test]
fn cached_sizes_follow_the_index_head_and_live_worktree() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let name = "目录 [1].txt";
    change(&g, name, "first\n");
    let base = g.text(&["rev-parse", "HEAD"]).unwrap();
    write(&g, name, "second\n");
    let file = g.load(Scope::default()).unwrap().status.work[0].clone();
    let patch = |source| g.patch(&source, &file).unwrap();
    assert_eq!(patch(Source::Work).adds, 1);
    write(&g, name, "second\nthird\n");
    assert_eq!(patch(Source::Work).adds, 2);

    // A rewritten index can have the same byte length but point to a
    // completely different blob. The live worktree is small in both cases.
    fs::File::create(g.root.join(name))
        .unwrap()
        .set_len(9 * 1024 * 1024)
        .unwrap();
    g.read(&["add", "--", name]).unwrap();
    write(&g, name, "short\n");
    assert!(patch(Source::Work).note.contains("8 MiB"));
    commit(&g, "large");
    let large = g.text(&["rev-parse", "HEAD"]).unwrap();
    g.read(&["add", "--", name]).unwrap();
    write(&g, name, "latest\n");
    assert_eq!(patch(Source::Work).adds, 1);
    assert!(patch(Source::Index).note.contains("8 MiB"));

    // Move only the branch ref. Neither the index nor the worktree changes.
    g.read(&["update-ref", "refs/heads/main", &base, &large])
        .unwrap();
    assert_eq!(patch(Source::Index).adds, 1);
    g.read(&["update-ref", "refs/heads/main", &large, &base])
        .unwrap();
    assert!(patch(Source::Index).note.contains("8 MiB"));
    g.read(&["pack-refs", "--all"]).unwrap();
    assert!(patch(Source::Index).note.contains("8 MiB"));
}

#[test]
fn preview_sizes_do_not_cross_repository_boundaries() {
    let tmp = Fixture::new();
    let a = tmp.repo();
    let b = tmp.init("other");
    for g in [&a, &b] {
        write(g, "same.txt", "tracked\n");
        g.read(&["add", "same.txt"]).unwrap();
        write(g, "same.txt", "work\n");
    }
    let f = a.status().unwrap().work.remove(0);
    assert_eq!(a.patch(&Source::Work, &f).unwrap().adds, 1);
    fs::File::create(b.root.join("same.txt"))
        .unwrap()
        .set_len(9 * 1024 * 1024)
        .unwrap();
    b.read(&["add", "same.txt"]).unwrap();
    write(&b, "same.txt", "work\n");
    assert!(b.patch(&Source::Work, &f).unwrap().note.contains("8 MiB"));
    assert_eq!(a.patch(&Source::Work, &f).unwrap().adds, 1);
}

#[test]
fn cold_previews_check_packed_versions_and_unfamiliar_indexes() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let name = "版本 [1].txt";
    write(&g, name, "base\n");
    g.read(&["add", "--", name]).unwrap();
    g.read(&["commit", "-qm", "base"]).unwrap();
    let parent = g.text(&["rev-parse", "HEAD"]).unwrap();
    fs::File::create(g.root.join(name))
        .unwrap()
        .set_len(8 * 1024 * 1024 + 1)
        .unwrap();
    g.read(&["add", "--", name]).unwrap();
    g.read(&["commit", "-qm", "large"]).unwrap();
    let oid = g.text(&["rev-parse", "HEAD"]).unwrap();
    g.read(&["repack", "-ad"]).unwrap();
    g.read(&["prune-packed"]).unwrap();
    write(&g, name, "tiny\n");
    let f = File {
        submodule: false,
        path: name.into(),
        old: None,
        code: 'M',
    };
    assert!(g.patch(&Source::Work, &f).unwrap().note.contains("8 MiB"));
    g.read(&["update-index", "--index-version", "4"]).unwrap();
    assert!(g.patch(&Source::Work, &f).unwrap().note.contains("8 MiB"));
    g.read(&["add", "--", name]).unwrap();
    let s = g.status().unwrap();
    assert!(
        g.patch(&Source::Index, &s.staged[0])
            .unwrap()
            .note
            .contains("8 MiB")
    );
    let files = g.files(&oid, Some(&parent)).unwrap();
    let src = Source::History {
        oid,
        parent: Some(parent),
    };
    assert!(g.patch(&src, &files[0]).unwrap().note.contains("8 MiB"));
    write(&g, name, "new\n");
    assert_eq!(g.patch(&Source::Work, &f).unwrap().adds, 1);
}

#[test]
fn loading_a_subdirectory_keeps_root_paths_and_stash_history() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let sub = g.root.join("sub");
    fs::create_dir(&sub).unwrap();
    change(&g, "sub/name", "initial\n");
    write(&g, "sub/name", "stash me\n");
    g.read(&["stash", "push", "-qm", "saved"]).unwrap();
    write(&g, "sub/name", "current\n");
    let repo = Git::new(sub).load(Scope::default()).unwrap();
    assert_eq!(
        repo.root.canonicalize().unwrap(),
        g.root.canonicalize().unwrap()
    );
    assert_eq!(repo.status.work[0].path, "sub/name");
    assert!(
        repo.refs
            .iter()
            .any(|r| r.group == 3 && r.name.contains("saved"))
    );
    assert_eq!(repo.recent_messages, ["initial"]);
    assert_eq!(
        g.patch(&Source::Work, &repo.status.work[0]).unwrap().adds,
        1
    );
}

#[test]
fn replacement_refs_bypass_cached_object_sizes_even_after_packing() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "name", "small\n");
    write(&g, "name", "edited\n");
    let f = g.status().unwrap().work.remove(0);
    assert_eq!(g.patch(&Source::Work, &f).unwrap().adds, 1);
    let old = g.text(&["rev-parse", ":0:name"]).unwrap();
    fs::File::create(g.root.join("large"))
        .unwrap()
        .set_len(9 * 1024 * 1024)
        .unwrap();
    let large = g.text(&["hash-object", "-w", "large"]).unwrap();
    g.read(&["replace", &old, &large]).unwrap();
    assert!(g.patch(&Source::Work, &f).unwrap().note.contains("8 MiB"));
    g.read(&["pack-refs", "--all"]).unwrap();
    assert!(g.patch(&Source::Work, &f).unwrap().note.contains("8 MiB"));
    g.read(&["replace", "-d", &old]).unwrap();
    assert_eq!(g.patch(&Source::Work, &f).unwrap().adds, 1);
}
