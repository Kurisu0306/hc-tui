//! hc-tui only: `[ui] workspace_tab_rows` next to linked-worktree nesting in
//! the expanded sidebar, on the local machine and on a remote one.
use super::agent_fixtures::press;
use super::endpoint_nav::{app_multi, pending_attach, remote};
use super::sidebar_tab_rows::{child_hit, tabbed};
use super::*;
use crate::chrome::sidebar_tab_rows::WorkspaceChild;
use crate::sidebar::fixture::machine;
use hc_proto::terminal::{Checkout, RepositoryFacts, Terminal};
use ratatui::layout::Rect;

/// `tabbed` in a checkout of the repository `acme-shop`: the main one, or
/// a linked worktree named `checkout`.
fn in_checkout(mut term: Terminal, core: &str, checkout: &str, linked: bool) -> Terminal {
    term.repository = Some(RepositoryFacts {
        core_id: core.into(),
        cwd: format!("/home/user/{checkout}"),
        state: "ready".into(),
        auto_label: None,
        checkout: Some(Checkout {
            repository_key: "acme-shop".into(),
            checkout_key: checkout.into(),
            repo_name: "acme-shop".into(),
            checkout_name: checkout.into(),
            repo_root: "/home/user/acme-shop".into(),
            is_linked_worktree: linked,
            is_bare: false,
        }),
        branch: None,
        ahead_behind: None,
    });
    term
}

/// One machine's group: `main` (tabs `dev`, `docs`) with linked worktrees
/// `wt-a` (tabs `dev`, `test`) and `wt-b` (one tab `dev` holding two
/// agents). The tab name `dev` repeats in every checkout.
fn group(core: &str, prefix: &str) -> Vec<Terminal> {
    let mut terms = Vec::new();
    let mut add = |n: &str, space: &str, tab: &str, status: &str, linked: bool| {
        let term = tabbed(&format!("{prefix}{n}"), space, tab, Some(status));
        terms.push(in_checkout(term, core, space, linked));
    };
    add("p1", "main", "dev", "working", false);
    add("p2", "main", "docs", "idle", false);
    add("a1", "wt-a", "dev", "working", true);
    add("a2", "wt-a", "test", "blocked", true);
    add("b1", "wt-b", "dev", "working", true);
    add("b2", "wt-b", "dev", "done", true);
    terms
}

pub(super) fn worktree_app(enabled: bool) -> App {
    let mut terms = group("id-local", "");
    terms.extend(group("id-host-a", "host-a/"));
    let mut app = app_multi(terms, vec![machine("host-a", "connected")]);
    pending_attach(&mut app);
    app.shell.status_indicators = crate::config::StatusIndicatorStyle::Symbols;
    app.shell.workspace_tab_rows = enabled;
    app.focused = Some("p1".into());
    app.refresh_projection();
    app
}

/// Tall enough that the whole tree fits the sidebar.
const H: u16 = 50;

fn lines(app: &mut App) -> Vec<String> {
    let backend = draw_to(app, 100, H);
    screen_lines(&backend)
        .into_iter()
        .map(|line| {
            line.chars()
                .take(26)
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

#[tokio::test]
async fn tab_rows_nest_under_linked_worktrees_on_each_machine() {
    let mut app = worktree_app(true);
    let lines = lines(&mut app);
    let group = |header: &str, badge: &str| {
        [
            format!(" ▾ {header:<21}{badge}│"),
            "   ◐ main               ▾│".to_owned(),
            "     │ ├ ◐ dev           │".to_owned(),
            "     │ └ ○ docs          │".to_owned(),
            "     ├─ × wt-a           │".to_owned(),
            "     │    ├ ◐ dev        │".to_owned(),
            "     │    └ × test       │".to_owned(),
            "     └─ ◐ wt-b           │".to_owned(),
            "          └ ◐ dev        │".to_owned(),
            "            ├ ◐ n-b1     │".to_owned(),
            "            └ ○ n-b2     │".to_owned(),
        ]
    };
    assert_eq!(lines[2..13], group("Local", " "));
    assert_eq!(lines[13..24], group("host-a", "●"));
}

#[tokio::test]
async fn a_workspace_without_a_worktree_below_it_keeps_the_plain_connectors() {
    let mut app = worktree_app(true);
    // Fold wt-a and wt-b away: nothing is listed below `main` any more.
    let key = snapshot_of(&app, &ClientEndpointId::Local).workspaces[0]
        .worktree
        .as_ref()
        .unwrap()
        .key
        .clone();
    app.shell_state.collapsed_groups.insert(key);
    app.focused = Some("p1".into());
    app.refresh_projection();
    let lines = lines(&mut app);
    assert_eq!(
        lines[3..6],
        [
            "   × main               ▸│",
            "     ├ ◐ dev             │",
            "     └ ○ docs            │",
        ]
    );
}

/// The workspace of the checkout `name` on `endpoint`.
fn workspace_in(app: &App, endpoint: &ClientEndpointId, name: &str) -> String {
    snapshot_of(app, endpoint)
        .workspaces
        .iter()
        .find(|ws| {
            ws.checkout
                .as_ref()
                .is_some_and(|c| c.checkout_name == name)
        })
        .unwrap_or_else(|| panic!("no checkout {name}"))
        .workspace_id
        .clone()
}

fn snapshot_of<'a>(
    app: &'a App,
    endpoint: &ClientEndpointId,
) -> &'a crate::chrome::snapshot::ClientShellSnapshot {
    app.projection
        .endpoints
        .iter()
        .find(|e| &e.endpoint_id == endpoint)
        .and_then(|e| e.snapshot.as_deref())
        .unwrap()
}

/// The child row of tab `label` in checkout `name` on `endpoint`.
fn tab_row(app: &App, endpoint: &ClientEndpointId, name: &str, label: &str) -> Rect {
    let workspace_id = workspace_in(app, endpoint, name);
    let tab = snapshot_of(app, endpoint)
        .tabs
        .iter()
        .find(|t| t.workspace_id == workspace_id && t.label == label)
        .unwrap_or_else(|| panic!("no tab {label} in {name}"));
    child_hit(
        app,
        endpoint,
        &WorkspaceChild::Tab {
            workspace_id,
            tab_id: tab.tab_id.clone(),
        },
    )
}

fn agent_row(app: &App, endpoint: &ClientEndpointId, pane_id: &str) -> Rect {
    child_hit(
        app,
        endpoint,
        &WorkspaceChild::Agent {
            pane_id: pane_id.into(),
        },
    )
}

/// The press lands on the row, and the focus lands on `pane` of the
/// workspace `name` on `endpoint`.
fn assert_click_focuses(
    app: &mut App,
    rect: Rect,
    endpoint: &ClientEndpointId,
    name: &str,
    pane: &str,
) {
    press(app, rect);
    draw_to(app, 100, H);
    assert_eq!(app.focused.as_deref(), Some(pane));
    assert_eq!(&app.projection.active_endpoint_id, endpoint);
    let expected = workspace_in(app, endpoint, name);
    assert_eq!(
        app.projection.snapshot.focused_workspace_id.as_deref(),
        Some(expected.as_str())
    );
}

#[tokio::test]
async fn clicks_on_rows_under_linked_worktrees_land_on_their_workspace_on_each_machine() {
    let mut app = worktree_app(true);
    draw_to(&mut app, 100, H);
    for (endpoint, prefix) in [(ClientEndpointId::Local, ""), (remote("host-a"), "host-a/")] {
        let pane = |n: &str| format!("{prefix}{n}");
        // `dev` exists in all three checkouts: each row finds its own.
        let rect = tab_row(&app, &endpoint, "wt-a", "dev");
        assert_click_focuses(&mut app, rect, &endpoint, "wt-a", &pane("a1"));
        let rect = tab_row(&app, &endpoint, "wt-a", "test");
        assert_click_focuses(&mut app, rect, &endpoint, "wt-a", &pane("a2"));
        let rect = agent_row(&app, &endpoint, &pane("b2"));
        assert_click_focuses(&mut app, rect, &endpoint, "wt-b", &pane("b2"));
        // No pane of the tab was remembered as focused: its first one.
        let rect = tab_row(&app, &endpoint, "wt-b", "dev");
        assert_click_focuses(&mut app, rect, &endpoint, "wt-b", &pane("b1"));
        let rect = tab_row(&app, &endpoint, "main", "docs");
        assert_click_focuses(&mut app, rect, &endpoint, "main", &pane("p2"));
        let rect = tab_row(&app, &endpoint, "main", "dev");
        assert_click_focuses(&mut app, rect, &endpoint, "main", &pane("p1"));
    }
}

/// The group toggle of the workspace of checkout `name`, on `endpoint`.
fn group_toggle(app: &App, endpoint: &ClientEndpointId, name: &str) -> Rect {
    let workspace_id = workspace_in(app, endpoint, name);
    app.hit_map
        .workspaces
        .iter()
        .find(|hit| &hit.endpoint_id == endpoint && hit.workspace_id == workspace_id)
        .and_then(|hit| hit.group_toggle.as_ref())
        .unwrap_or_else(|| panic!("no group toggle on {name}"))
        .0
}

fn rows_of_checkout(app: &App, endpoint: &ClientEndpointId, name: &str) -> usize {
    let workspace_id = workspace_in(app, endpoint, name);
    app.hit_map
        .extra
        .workspace_children
        .iter()
        .filter(|(_, ep, child)| {
            ep == endpoint
                && match child {
                    WorkspaceChild::Tab {
                        workspace_id: id, ..
                    }
                    | WorkspaceChild::More { workspace_id: id } => *id == workspace_id,
                    WorkspaceChild::Agent { pane_id } => snapshot_of(app, endpoint)
                        .agents
                        .iter()
                        .any(|a| &a.pane_id == pane_id && a.workspace_id == workspace_id),
                }
        })
        .count()
}

#[tokio::test]
async fn collapsing_a_worktree_group_hides_its_children_tab_rows_on_either_machine() {
    let mut app = worktree_app(true);
    draw_to(&mut app, 100, H);
    let host = remote("host-a");
    let local = ClientEndpointId::Local;
    assert_eq!(rows_of_checkout(&app, &local, "wt-a"), 2);
    assert_eq!(rows_of_checkout(&app, &local, "wt-b"), 3);

    // The toggle sits on the parent's own row, clear of its tab rows.
    let toggle = group_toggle(&app, &local, "main");
    assert_eq!(
        app.hit_map
            .extra
            .workspace_children
            .iter()
            .filter(|(r, ..)| r.y == toggle.y)
            .count(),
        0
    );
    press(&mut app, toggle);
    draw_to(&mut app, 100, H);
    assert_eq!(
        app.focused.as_deref(),
        Some("p1"),
        "the toggle does not focus"
    );
    assert_eq!(rows_of_checkout(&app, &local, "wt-a"), 0);
    assert_eq!(rows_of_checkout(&app, &local, "wt-b"), 0);
    assert_eq!(
        rows_of_checkout(&app, &local, "main"),
        2,
        "the parent keeps its own"
    );
    assert_eq!(
        rows_of_checkout(&app, &host, "wt-a"),
        2,
        "host-a is unaffected"
    );

    // host-a collapses on its own toggle; local stays collapsed.
    let toggle = group_toggle(&app, &host, "main");
    press(&mut app, toggle);
    draw_to(&mut app, 100, H);
    assert_eq!(rows_of_checkout(&app, &host, "wt-a"), 0);
    assert_eq!(rows_of_checkout(&app, &host, "wt-b"), 0);
    assert_eq!(rows_of_checkout(&app, &host, "main"), 2);

    // Focus inside a folded group keeps that child, rows and all.
    app.focused = Some("a2".into());
    app.refresh_projection();
    draw_to(&mut app, 100, H);
    assert_eq!(rows_of_checkout(&app, &local, "wt-a"), 2);
    assert_eq!(rows_of_checkout(&app, &local, "wt-b"), 0);
    let rect = tab_row(&app, &local, "wt-a", "dev");
    assert_click_focuses(&mut app, rect, &local, "wt-a", "a1");

    // The toggle opens the group again with every child's rows.
    let toggle = group_toggle(&app, &local, "main");
    press(&mut app, toggle);
    draw_to(&mut app, 100, H);
    assert_eq!(rows_of_checkout(&app, &local, "wt-b"), 3);
    let rect = agent_row(&app, &local, "b1");
    assert_click_focuses(&mut app, rect, &local, "wt-b", "b1");
}

#[tokio::test]
async fn the_group_toggles_sit_on_the_parents_own_rows_among_tab_rows() {
    let mut app = worktree_app(true);
    let backend = draw_to(&mut app, 100, H);
    for endpoint in [ClientEndpointId::Local, remote("host-a")] {
        let toggle = group_toggle(&app, &endpoint, "main");
        let row = &screen_lines(&backend)[usize::from(toggle.y)];
        assert!(row.contains("main"), "{row}");
        assert_eq!(backend.buffer()[(toggle.x, toggle.y)].symbol(), "▾");
    }
}

/// Compact, the folded strip and rail, and the mobile layout draw exactly
/// what they draw with the setting off.
#[tokio::test]
async fn other_layouts_ignore_the_setting() {
    type Variant = (&'static str, fn(&mut App), u16);
    let variants: [Variant; 5] = [
        ("compact", |app| app.shell.compact_sidebar = true, 100),
        (
            "folded strip",
            |app| app.shell_state.sidebar_collapsed = true,
            100,
        ),
        (
            "rail",
            |app| {
                app.shell_state.sidebar_collapsed = true;
                app.shell.sidebar_collapsed_mode = crate::config::SidebarCollapsedModeConfig::Rail;
            },
            100,
        ),
        (
            "compact rail",
            |app| {
                app.shell.compact_sidebar = true;
                app.shell_state.sidebar_collapsed = true;
                app.shell.sidebar_collapsed_mode = crate::config::SidebarCollapsedModeConfig::Rail;
            },
            100,
        ),
        ("mobile", |app| app.shell.mobile_width_threshold = 60, 40),
    ];
    for (name, apply, width) in variants {
        let (mut off, mut on) = (worktree_app(false), worktree_app(true));
        for app in [&mut off, &mut on] {
            apply(app);
            app.area = (width, 30);
        }
        let (a, b) = (draw_to(&mut off, width, 30), draw_to(&mut on, width, 30));
        assert_eq!(a.buffer(), b.buffer(), "{name}");
        assert!(on.hit_map.extra.workspace_children.is_empty(), "{name}");
    }
}
