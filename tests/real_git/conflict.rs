use super::*;
use ConflictOp::*;

fn merge(g: &Git, files: &[(&str, Option<&str>, Option<&str>)]) -> Status {
    let save = |msg: &str| {
        g.read(&["add", "-A"]).unwrap();
        g.read(&["commit", "-qm", msg]).unwrap();
    };
    for &(path, _, _) in files {
        write(g, path, "base\n");
    }
    save("base");
    for side in ["other", "main"] {
        if side == "other" {
            g.read(&["switch", "-c", side]).unwrap();
        } else {
            g.read(&["switch", side]).unwrap();
        }
        for &(path, ours, theirs) in files {
            match if side == "main" { ours } else { theirs } {
                Some(text) => write(g, path, text),
                None => fs::remove_file(g.root.join(path)).unwrap(),
            }
        }
        save(side);
    }
    assert!(g.read(&["merge", "--no-edit", "other"]).is_err());
    let now = g.status().unwrap();
    assert_eq!(now.conflicts, files.len());
    now
}

fn apply(g: &Git, status: &Status, path: &str, op: ConflictOp) -> Status {
    let plan = g.prepare_conflict(status, path, op).unwrap();
    g.execute(&status.head, &Action::Conflict(Box::new(plan)))
        .unwrap();
    g.status().unwrap()
}

#[test]
fn conflict_sides_remerge_manual_result_and_exact_undo_are_path_local() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let path = "-说明 [x].txt";
    let other = "-说明 x.txt";
    let start = merge(
        &g,
        &[
            (path, Some("ours\n"), Some("theirs\n")),
            (other, Some("mine\n"), Some("remote\n")),
        ],
    );
    let read = |p: &str| fs::read_to_string(g.root.join(p)).unwrap();
    let untouched = read(other);
    let index = || g.read(&["ls-files", "-u", "-z"]).unwrap();
    let original = index();
    write(&g, path, "draft");
    let now = apply(&g, &start, path, Remerge);
    let merged = read(path);
    assert!(merged.contains("<<<<<<<") && merged.contains("ours\n") && merged.contains("theirs\n"));
    assert_eq!(index(), original);
    let now = apply(&g, &now, path, Ours);
    assert_eq!(read(path), "ours\n");
    assert_eq!(now.conflicts, 1);
    assert!(now.staged.is_empty() && now.index.is_empty());
    assert_eq!(now.changes, 1);
    assert_eq!(now.resolved.get(path), start.unmerged.get(path));
    assert!(!now.work.iter().any(|f| f.path == path));
    assert!(g.prepare_conflict(&now, path, Theirs).is_err());
    let now = apply(&g, &now, path, Unresolve);
    assert_eq!(index(), original);
    assert_eq!(read(path), "ours\n");
    let now = apply(&g, &now, path, Theirs);
    assert_eq!(read(path), "theirs\n");
    assert_eq!(g.text(&["show", &format!(":0:{path}")]).unwrap(), "theirs");
    assert_eq!(now.staged.len(), 1);
    let now = apply(&g, &now, path, Unresolve);
    assert_eq!(index(), original);
    write(&g, path, "manual\n");
    let now = apply(&g, &now, path, Resolve);
    assert_eq!(g.text(&["show", &format!(":0:{path}")]).unwrap(), "manual");
    assert_eq!(read(other), untouched);
    assert_eq!(now.unmerged.get(other), start.unmerged.get(other));
    let now = apply(&g, &now, other, Ours);
    assert_eq!(now.resolved.len(), 2);
    commit(&g, "done");
    assert!(g.status().unwrap().resolved.is_empty());
}

#[test]
fn conflict_modify_delete_in_both_directions_and_missing_stage_zero() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let a = "删除 [a]";
    let b = "删除 a";
    let mut status = merge(&g, &[(a, None, Some("incoming")), (b, Some("local"), None)]);
    let original = status.unmerged.clone();
    for (path, delete, keep, text) in [(a, Ours, Theirs, "incoming"), (b, Theirs, Ours, "local")] {
        assert!(g.prepare_conflict(&status, path, Remerge).is_err());
        let plan = g.prepare_conflict(&status, path, delete).unwrap();
        assert!(plan.deletes());
        g.execute(&status.head, &Action::Conflict(Box::new(plan)))
            .unwrap();
        let now = g.status().unwrap();
        assert!(!g.root.join(path).exists());
        assert!(g.read(&["ls-files", "-s", "--", path]).unwrap().is_empty());
        let now = apply(&g, &now, path, Unresolve);
        assert_eq!(now.unmerged.get(path), original.get(path));
        assert!(!g.root.join(path).exists());
        status = apply(&g, &now, path, keep);
        assert_eq!(fs::read_to_string(g.root.join(path)).unwrap(), text);
        assert_eq!(g.text(&["show", &format!(":0:{path}")]).unwrap(), text);
    }
    assert_eq!(fs::read_to_string(g.root.join(a)).unwrap(), "incoming");
    assert_eq!(status.conflicts, 0);
}

#[test]
fn conflict_rejects_stale_work_index_and_missing_undo() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let path = "data";
    let s = merge(&g, &[(path, Some("one"), Some("two"))]);
    let action = |s, op| Action::Conflict(Box::new(g.prepare_conflict(s, path, op).unwrap()));
    let overwrite = action(&s, Theirs);
    write(&g, path, "edit");
    assert!(g.execute(&s.head, &overwrite).is_err());
    assert_eq!(fs::read_to_string(g.root.join(path)).unwrap(), "edit");
    let old = action(&s, Ours);
    let now = apply(&g, &s, path, Resolve);
    assert!(g.execute(&s.head, &old).is_err());
    let undo = action(&now, Unresolve);
    write(&g, path, "newer");
    g.read(&["add", "--", path]).unwrap();
    write(&g, path, "edit");
    assert!(g.execute(&s.head, &undo).is_err());
    assert_eq!(g.text(&["show", ":data"]).unwrap(), "newer");
    let undo = action(&g.status().unwrap(), Unresolve);
    g.read(&["update-index", "--clear-resolve-undo"]).unwrap();
    assert!(g.execute(&s.head, &undo).is_err());
    assert!(g.prepare_conflict(&now, path, Unresolve).is_err());
    assert_eq!(g.status().unwrap().conflicts, 0);
}

#[test]
fn conflict_rejects_binary_remerge_and_directory_replacement() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let status = merge(
        &g,
        &[
            ("bin", Some("a\0b"), Some("b\0a")),
            ("file", Some("one"), None),
        ],
    );
    assert!(
        g.prepare_conflict(&status, "bin", Remerge)
            .unwrap_err()
            .contains("二进制")
    );
    let delete = g.prepare_conflict(&status, "file", Theirs).unwrap();
    fs::remove_file(g.root.join("file")).unwrap();
    fs::create_dir(g.root.join("file")).unwrap();
    write(&g, "file/child", "keep");
    assert!(
        g.execute(&status.head, &Action::Conflict(Box::new(delete)))
            .is_err()
    );
    assert!(g.prepare_conflict(&status, "file", Resolve).is_err());
    assert_eq!(
        fs::read_to_string(g.root.join("file/child")).unwrap(),
        "keep"
    );
    assert_eq!(g.status().unwrap().unmerged, status.unmerged);
}
