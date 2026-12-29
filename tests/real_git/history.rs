use super::*;

#[test]
fn search_includes_remote_history_messages_authors_and_renamed_paths() {
    use SearchField::*;
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "old [1].txt", "base");
    g.read(&["mv", "old [1].txt", "新文件.txt"]).unwrap();
    g.read(&["commit", "-qm", "renamed", "-m", "正文关键词"])
        .unwrap();
    let renamed = g.text(&["rev-parse", "HEAD"]).unwrap();
    g.read(&["update-ref", "refs/remotes/origin/feature", "HEAD"])
        .unwrap();
    g.read(&["switch", "--detach", "HEAD~1"]).unwrap();
    g.read(&["branch", "-f", "main", "HEAD"]).unwrap();
    let head = g.status().unwrap().head;
    let search = |field, text: &str| {
        let query = Search {
            field,
            pattern: Some(regex::Regex::new(&regex::escape(text)).unwrap()),
            dates: None,
        };
        g.search(query, &head, 0).unwrap().log
    };
    assert_eq!(search(File, "old [1]").len(), 2);
    assert_eq!(search(File, "新文件")[0].oid, renamed);
    assert_eq!(search(Message, "正文关键词")[0].oid, renamed);
    assert_eq!(search(Message, &renamed[..12])[0].oid, renamed);
    assert_eq!(search(Author, "test@example.invalid").len(), 2);
    assert!(search(Author, "正文关键词").is_empty());
    assert!(search(Message, "新文件").is_empty());
}

#[test]
fn current_local_branch_is_the_first_history_badge() {
    let tmp = Fixture::new();
    let g = tmp.repo();
    change(&g, "demo", "base");
    g.read(&["branch", "another"]).unwrap();
    g.read(&["tag", "main"]).unwrap();
    let repo = g.load(Scope::default()).unwrap();
    let badges = &repo.log[0].labels;
    assert_eq!(badges.len(), 3);
    assert_eq!(repo.refs[badges[0]].key, "refs/heads/main");
    assert!(repo.refs[badges[0]].is_current_branch(repo.current()));
    assert!(
        badges[1..]
            .iter()
            .all(|&i| !repo.refs[i].is_current_branch(repo.current()))
    );

    g.read(&["switch", "--detach", "HEAD"]).unwrap();
    let detached = g.load(Scope::default()).unwrap();
    assert!(
        detached
            .refs
            .iter()
            .all(|r| !r.is_current_branch(detached.current()))
    );
}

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

    let mut paged = first;
    for count in [400, 600, 3000] {
        let query = paged.history_query(Scope {
            count,
            ..Scope::default()
        });
        let page = g.history_page(query).unwrap().unwrap();
        assert!(page.append);
        assert_eq!(page.log.len(), count - paged.log.len());
        paged.apply_page(page);
        assert_eq!(paged.more, count < 3000);
    }
    for (a, b) in paged.log.iter().zip(&all.log) {
        assert_eq!(a.oid, b.oid);
        assert_eq!(a.labels, b.labels);
        assert_eq!(a.graph, b.graph);
    }

    let mut first = g.load(Scope::default()).unwrap();
    let scope = Scope {
        count: PAGE * 2,
        ..Default::default()
    };
    let query = first.history_query(scope.clone());
    first.log.last_mut().unwrap().oid.clear();
    assert!(
        g.history_page(first.history_query(scope))
            .unwrap()
            .is_none()
    );
    g.read(&["branch", "moved", "HEAD~1"]).unwrap();
    assert!(g.history_page(query).unwrap().is_none());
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
    let wide = Patch::parse("@@ -0,0 +1 @@\n+中文\t12345678901234567890\n".as_bytes());
    assert_eq!(wide.max_width, 26);
    assert!(
        Patch::parse(&vec![b'a'; 2 * 1024 * 1024 + 1])
            .note
            .contains("2 MiB")
    );
}

#[test]
fn wide_graph_keeps_lane_positions_after_merges_and_page_breaks() {
    use smallgit::graph::Layout;
    let mut commits: Vec<_> = (0..120)
        .map(|i| Commit {
            oid: format!("commit-{i}"),
            parents: if i < 80 {
                vec![format!("commit-{}", i + 40)]
            } else {
                vec![]
            },
            ..Default::default()
        })
        .collect();
    commits[51].parents.push("commit-54".into());
    let mut layout = Layout::new("commit-0");
    for page in commits.chunks_mut(17) {
        layout.extend(page);
    }
    for (i, c) in commits.iter().enumerate() {
        assert_eq!(c.graph.column, if i < 80 { i % 40 } else { 0 });
        assert_eq!(c.graph.color, i % 40);
    }
    assert!(commits[51].graph.edges.contains(&(11, 14, 14)));
}
