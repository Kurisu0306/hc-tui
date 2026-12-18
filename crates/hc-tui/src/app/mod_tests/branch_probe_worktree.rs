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
