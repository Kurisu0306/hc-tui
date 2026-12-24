//! Dynamic Git worktree grouping via the workspace branch probe on official
//! `hc` and workspace context-menu `Collapse` / `Expand`.
use super::branch_probe_support::{
    Answers, METHODS, execs, next_reply, publish, ran, serve, workspace_menu,
};
use super::waiting::waiting_app;
use super::*;
use crate::sidebar::fixture::term;
use std::sync::Arc;
use tokio::sync::mpsc;

#[tokio::test]
async fn group_worktrees_on_official_core_nests_linked_worktree_under_main() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let answers: Answers = Arc::new(|req| {
        let cwd = req["params"]["argv"][2].as_str().unwrap_or("");
        if cwd == "/home/user/acme-shop" {
            ran(
                0,
                false,
                "/home/user/acme-shop\n/home/user/acme-shop/.git\n/home/user/acme-shop/.git\nmain\n",
                "",
            )
        } else {
            ran(
                0,
                false,
                "/home/user/.herdr/worktrees/acme-shop/feat-x\n/home/user/acme-shop/.git/worktrees/feat-x\n/home/user/acme-shop/.git\nfeat-x\n",
                "",
            )
        }
    });
    let serve = serve(rpc_rx, requests, METHODS, answers);
    let mut main_t = term("t1");
    main_t.cwd = "/home/user/acme-shop".into();
    let mut linked_t = term("t2");
    linked_t.cwd = "/home/user/.herdr/worktrees/acme-shop/feat-x".into();
    publish(&mut app, vec![main_t, linked_t], &[]);
    next_reply(&mut app).await;
    next_reply(&mut app).await;

    let expanded = screen_lines(&draw_to(&mut app, 120, 40)).join("\n");
    assert!(
        expanded.contains("acme-shop") && expanded.contains("main") && expanded.contains("feat-x"),
        "expected grouped spaces in expanded sidebar:\n{expanded}"
    );
    assert_eq!(
        workspace_menu(&mut app),
        [
            "Rename",
            "Close",
            "New worktree",
            "Open worktree...",
            "Collapse"
        ]
    );
    // The linked child row offers the delete action on official `hc` too:
    // git runs through machine.exec (issue #129).
    let child_hit = app.hit_map.workspaces[1].clone();
    app.context_menu_press((child_hit.rect.x, child_hit.rect.y));
    let child_labels: Vec<_> = app
        .menu
        .take()
        .expect("child workspace opens a menu")
        .items()
        .iter()
        .map(|item| item.label)
        .collect();
    assert_eq!(
        child_labels,
        ["Rename", "Close", "Delete worktree checkout..."]
    );

    // Activating "Collapse" in the parent's menu actually collapses the group.
    let parent_hit = app.hit_map.workspaces[0].clone();
    app.context_menu_press((parent_hit.rect.x, parent_hit.rect.y));
    let down = term_key(
        hc_vt::Key::ArrowDown,
        hc_vt::Mods::NONE,
        hc_vt::Action::Press,
    );
    let enter = term_key(hc_vt::Key::Enter, hc_vt::Mods::NONE, hc_vt::Action::Press);
    // Collapse is the fifth item now that the worktree actions are live.
    for _ in 0..4 {
        app.menu_key(&down);
    }
    app.menu_key(&enter);
    assert!(
        app.notice.is_none(),
        "unexpected notice: {:?}",
        app.notice.as_ref().map(|n| &n.title)
    );
    assert!(!app.shell_state.collapsed_groups.is_empty());
    assert_eq!(
        workspace_menu(&mut app),
        [
            "Rename",
            "Close",
            "New worktree",
            "Open worktree...",
            "Expand"
        ]
    );

    // Expanding it back restores the grouped child in the compact sidebar.
    app.context_menu_press((parent_hit.rect.x, parent_hit.rect.y));
    for _ in 0..4 {
        app.menu_key(&down);
    }
    app.menu_key(&enter);
    assert!(app.shell_state.collapsed_groups.is_empty());

    app.shell.compact_sidebar = true;
    let compact = screen_lines(&draw_to(&mut app, 120, 40)).join("\n");
    assert!(
        compact.contains("└ feat-x"),
        "linked worktree should render tree connector in compact sidebar:\n{compact}"
    );
    assert_eq!(execs(&mut recorded).len(), 2);
    serve.abort();
}

/// `t1` alone in a space hc-tui made and no one named, working in `cwd`.
fn publish_unnamed_space(app: &mut App, cwd: &str, custom_label: bool) {
    let mut shell = term("t1");
    shell.cwd = cwd.into();
    shell.labels.insert("herdr.space".into(), "s1".into());
    shell.labels.insert("herdr.tab".into(), "tab1".into());
    let mut own = crate::structure::Document::default();
    own.adoptions.insert(
        crate::project::layout_key(None, "space:2:s1"),
        crate::structure::Adoption {
            space: "s1".into(),
            name: "web".into(),
            custom_label,
            ..Default::default()
        },
    );
    app.view = crate::sidebar::fixture::view(vec![shell], vec![]);
    app.view.documents_mut().insert(
        hc_proto::watch::DocKey {
            machine: None,
            name: "hc-tui".into(),
        },
        Arc::new(hc_proto::watch::Document {
            value: serde_json::to_value(own).unwrap(),
            version: 1,
            ..Default::default()
        }),
    );
    app.reconcile_published_view();
}

#[tokio::test]
async fn a_space_no_one_named_is_named_for_its_repository() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, _recorded) = mpsc::channel(64);
    let answers: Answers = Arc::new(|req| {
        let cwd = req["params"]["argv"][2].as_str().unwrap_or("");
        if cwd.starts_with("/src/acme") {
            ran(
                0,
                false,
                "/src/acme\n/src/acme/.git\n/src/acme/.git\nmain\n",
                "",
            )
        } else {
            ran(128, false, "", "fatal: not a git repository")
        }
    });
    let serve = serve(rpc_rx, requests, METHODS, answers);
    let label = |app: &App| app.projection.snapshot.workspaces[0].label.clone();

    publish_unnamed_space(&mut app, "/src/acme/web", false);
    assert_eq!(label(&app), "web", "the folder until git answers");
    next_reply(&mut app).await;
    assert_eq!(label(&app), "acme");
    // Another folder outside any repository names the space again.
    publish_unnamed_space(&mut app, "/tmp/scratch", false);
    next_reply(&mut app).await;
    assert_eq!(label(&app), "scratch");
    // A name the user chose stays.
    publish_unnamed_space(&mut app, "/src/acme/web", true);
    next_reply(&mut app).await;
    assert_eq!(label(&app), "web");
    serve.abort();
}
