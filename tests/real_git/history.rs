use super::*;

#[test]
fn large_log_pages_keep_the_same_graph() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    let mut data = String::new();
    for n in 0..3000 {
        let msg = format!("提交 {n}");
        data.push_str(&format!("commit refs/heads/main\ncommitter Test <test@example.invalid> {} +0000\ndata {}\n{msg}\n\n",1700000000+n,msg.len()));
    }
    g.run(
        &["fast-import", "--quiet"],
        Some(data.as_bytes()),
        1024,
        false,
    )
    .unwrap();
    let first = g.load(Scope::default()).unwrap();
    assert!(first.more);
    assert_eq!(first.log.len(), PAGE);
    assert_eq!(first.log[0].subject, "提交 2999");
    let all = g
        .load(Scope {
            count: 3000,
            ..Scope::default()
        })
        .unwrap();
    assert_eq!(all.log.len(), 3000);
    assert!(!all.more);
    assert_eq!(
        first.log[PAGE - 1].graph.edges,
        all.log[PAGE - 1].graph.edges
    );
    assert_eq!(first.log[PAGE - 1].parents[0], all.log[PAGE].oid);
}

#[test]
fn line_numbers_restart_at_each_hunk() {
    let patch = Patch::parse(
        b"@@ -1,2 +1 @@\n-a\n b\n@@ -32 +31,2 @@\n c\n+++new\n\\ No newline at end of file\n",
    );
    assert_eq!((patch.adds, patch.dels), (1, 1));
    assert_eq!(
        (patch.lines[4].old, patch.lines[4].new),
        (Some(32), Some(31))
    );
    assert_eq!(patch.lines[5].text, "++new");
    assert_eq!(patch.lines[5].new, Some(32));
    assert_eq!(patch.lines[6].new, None);
    assert!(
        Patch::parse(&vec![b'a'; 2 * 1024 * 1024 + 1])
            .note
            .contains("2 MiB")
    );
}
