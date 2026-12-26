use super::*;

#[test]
fn branch_and_pull_show_progress_and_release_the_workspace() {
    let (tmp, g) = fixture();
    fs::write(g.root.join("readme.md"), "demo\n").unwrap();
    g.read(&["add", "readme.md"]).unwrap();
    g.read(&["commit", "-qm", "初始化项目"]).unwrap();
    g.read(&["branch", "preview"]).unwrap();
    let origin = tmp.0.join("origin.git");
    g.read(&["init", "--bare", "-b", "main", origin.to_str().unwrap()])
        .unwrap();
    g.read(&["remote", "add", "origin", origin.to_str().unwrap()])
        .unwrap();
    g.read(&["push", "-u", "origin", "main"]).unwrap();
    let mut w = WindowTest {
        app: Desktop::new(Some(g.root.clone())),
        ctx: Context::new(theme()),
        screen: Offscreen::new(1400., 860. + TITLE_HEIGHT as f32, 1.).unwrap(),
    };
    w.wait();
    for (action, label, remote) in [
        (
            Action::Switch {
                branch: "preview".into(),
                create: false,
            },
            "切换分支",
            false,
        ),
        (
            Action::Remote {
                kind: Network::Pull,
                remote: "origin".into(),
                branch: "main".into(),
            },
            "拉取",
            true,
        ),
    ] {
        w.app.state.request(Job::Write(action));
        w.ctx.input.shortcuts.push(Shortcut::command('w'));
        w.frame();
        assert!(w.app.state.locked());
        assert!(w.app.state.ready());
        assert_eq!(w.app.state.busy_label(), Some(label));
        let tree = w.ctx.accessibility();
        let node = tree
            .nodes
            .iter()
            .map(|(_, n)| n)
            .find(|n| n.role() == Role::ProgressIndicator)
            .expect("center spinner");
        assert_eq!(node.label(), Some(label));
        let rect = node.bounds().unwrap();
        assert!((rect.x0 - 700.).abs() < 132. && (rect.y0 - 430.).abs() < 36.);
        assert_eq!(
            tree.nodes.iter().any(|(_, n)| n.role() == Role::Button
                && n.label() == Some("停止")
                && n.bounds().is_some_and(|b| b.y0 < 500.)),
            remote
        );
        w.screenshot(if remote {
            "loading-pull"
        } else {
            "loading-branch"
        });
        w.wait();
        assert!(!w.app.state.locked());
        assert!(
            !w.ctx
                .accessibility()
                .nodes
                .iter()
                .any(|(_, n)| n.role() == Role::ProgressIndicator)
        );
        assert_eq!(w.app.state.repo.current().branch, "preview");
    }
}
