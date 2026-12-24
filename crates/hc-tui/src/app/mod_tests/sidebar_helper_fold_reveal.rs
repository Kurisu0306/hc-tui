//! App-level helper fold toggle tests for deep peeking `Blocked` descendants
//! across expanded, pinned, compact, rail, and remote sidebar projections.

use super::endpoint_nav::{app_multi, pending_attach};
use super::*;
use crate::config::{AgentPanelSortConfig, SidebarCollapsedModeConfig};
use crate::input::KeybindAction as A;
use crate::sidebar::fixture::{agent, machine};
use hc_proto::terminal::Terminal;

fn spaced_parent(
    address: &str,
    name: &str,
    space: &str,
    status: &str,
    created_ms: u64,
) -> Terminal {
    let mut term = agent(address, status);
    term.name = Some(name.into());
    term.created_ms = created_ms;
    term.labels.insert("herdr.space".into(), space.into());
    term.labels.insert("herdr.tab".into(), "tab".into());
    term
}

fn worker_node(address: &str, name: &str, parent: &str, status: &str, created_ms: u64) -> Terminal {
    let mut term = agent(address, status);
    term.name = Some(name.into());
    term.parent = Some(parent.into());
    term.created_ms = created_ms;
    term
}

fn fold_reveal_app(
    terms: Vec<Terminal>,
    machines: Vec<hc_proto::machine::MachineView>,
    pinned_agents: bool,
    compact_sidebar: bool,
    collapsed_mode: SidebarCollapsedModeConfig,
    sidebar_collapsed: bool,
) -> App {
    let mut app = app_multi(terms, machines);
    pending_attach(&mut app);
    app.area = (120, 40);
    app.shell.agent_panel_sort = AgentPanelSortConfig::Spaces;
    app.shell.agent_panel_space_headers = true;
    app.shell.nest_worker_terminals = true;
    app.shell.fold_worker_helpers = true;
    app.shell.pinned_agents = pinned_agents;
    app.shell.compact_sidebar = compact_sidebar;
    app.shell.sidebar_collapsed_mode = collapsed_mode;
    app.shell_state.sidebar_collapsed = sidebar_collapsed;
    app.refresh_projection();
    app
}

fn focus_and_toggle(app: &mut App, pane_id: &str) {
    app.focused = Some(pane_id.into());
    app.refresh_projection();
    app.on_action(A::ToggleWorkerHelpers, 120);
}

#[tokio::test]
async fn toggle_from_three_and_four_level_peeking_blocked_targets_outermost_folded_ancestor() {
    let terms = vec![
        spaced_parent("t1", "root-lead", "acme-shop", "working", 0),
        worker_node("t2", "mid-worker", "t1", "working", 1),
        worker_node("t3", "deep-worker", "t2", "working", 2),
        worker_node("t4", "leaf-blk", "t3", "blocked", 3),
    ];
    let mut app = fold_reveal_app(
        terms,
        vec![],
        false,
        false,
        SidebarCollapsedModeConfig::Compact,
        false,
    );

    let before_lines = screen_lines(&draw_to(&mut app, 120, 40));
    assert!(before_lines.iter().any(|l| l.contains("root-lead")));
    assert!(before_lines.iter().any(|l| l.contains("leaf-blk")));
    assert!(!before_lines.iter().any(|l| l.contains("mid-worker")));

    // First toggle from 4th-level peeking Blocked leaf must expand outermost folded `t1`.
    focus_and_toggle(&mut app, "t4");
    assert!(
        app.shell_state.expanded_agent_helpers.contains("t1"),
        "expected outermost folded ancestor `t1` to expand, got {:?}",
        app.shell_state.expanded_agent_helpers
    );
    assert!(
        !app.shell_state.expanded_agent_helpers.contains("t3"),
        "must not invisibly toggle hidden parent `t3`: {:?}",
        app.shell_state.expanded_agent_helpers
    );
    let after_first_lines = screen_lines(&draw_to(&mut app, 120, 40));
    assert!(after_first_lines.iter().any(|l| l.contains("mid-worker")));

    // Second toggle while focused on `t4` expands next folded layer (`t2`), not collapsing `t1`.
    focus_and_toggle(&mut app, "t4");
    assert!(app.shell_state.expanded_agent_helpers.contains("t1"));
    assert!(app.shell_state.expanded_agent_helpers.contains("t2"));
    assert!(!app.shell_state.expanded_agent_helpers.contains("t3"));
    let after_second_lines = screen_lines(&draw_to(&mut app, 120, 40));
    assert!(after_second_lines.iter().any(|l| l.contains("deep-worker")));

    // Third toggle expands `t3`, fourth collapses nearest enclosing parent `t3`.
    focus_and_toggle(&mut app, "t4");
    assert!(app.shell_state.expanded_agent_helpers.contains("t3"));
    focus_and_toggle(&mut app, "t4");
    assert!(!app.shell_state.expanded_agent_helpers.contains("t3"));
    assert!(app.shell_state.expanded_agent_helpers.contains("t1"));
    assert!(app.shell_state.expanded_agent_helpers.contains("t2"));

    // Pre-expanded intermediate `t2` inside folded `t1` still targets outermost folded `t1`.
    app.shell_state.expanded_agent_helpers.clear();
    app.shell_state.expanded_agent_helpers.insert("t2".into());
    focus_and_toggle(&mut app, "t4");
    assert!(app.shell_state.expanded_agent_helpers.contains("t1"));
    assert!(app.shell_state.expanded_agent_helpers.contains("t2"));
}

#[tokio::test]
async fn toggle_from_peeking_blocked_with_nested_child_targets_outer_folded_root_first() {
    for grandchild_status in ["working", "blocked"] {
        let terms = vec![
            spaced_parent("t1", "root-lead", "acme-shop", "working", 0),
            worker_node("t2", "mid-worker", "t1", "working", 1),
            worker_node("t3", "peeking-blk", "t2", "blocked", 2),
            worker_node("t4", "blk-child", "t3", grandchild_status, 3),
        ];
        let mut app = fold_reveal_app(
            terms,
            vec![],
            false,
            false,
            SidebarCollapsedModeConfig::Compact,
            false,
        );

        // `t3` has child `t4`, but `t1` is folded so toggling from `t3` must open `t1` first.
        focus_and_toggle(&mut app, "t3");
        assert!(
            app.shell_state.expanded_agent_helpers.contains("t1"),
            "status={grandchild_status}: expected `t1` first, got {:?}",
            app.shell_state.expanded_agent_helpers
        );
        assert!(!app.shell_state.expanded_agent_helpers.contains("t3"));

        // Next toggle opens `t2`.
        focus_and_toggle(&mut app, "t3");
        assert!(app.shell_state.expanded_agent_helpers.contains("t2"));
        assert!(!app.shell_state.expanded_agent_helpers.contains("t3"));

        // Once all strict ancestors (`t1`, `t2`) are open, toggling on `t3` toggles `t3` itself.
        focus_and_toggle(&mut app, "t3");
        assert!(app.shell_state.expanded_agent_helpers.contains("t3"));
        if grandchild_status == "working" {
            let lines = screen_lines(&draw_to(&mut app, 120, 40));
            assert!(lines.iter().any(|l| l.contains("blk-child")));
        }
    }
}

#[tokio::test]
async fn toggle_reveal_works_across_pinned_compact_rail_and_remote_endpoints() {
    // Pinned parent `t1` with 3-level peeking Blocked descendant.
    let mut pinned = fold_reveal_app(
        vec![
            spaced_parent("t1", "pin-root", "acme-shop", "working", 0),
            worker_node("t2", "pin-mid", "t1", "working", 1),
            worker_node("t3", "pin-blk", "t2", "blocked", 2),
        ],
        vec![],
        true,
        false,
        SidebarCollapsedModeConfig::Compact,
        false,
    );
    pinned.shell_state.pinned_agents.insert("t1".into());
    focus_and_toggle(&mut pinned, "t3");
    assert!(pinned.shell_state.expanded_agent_helpers.contains("t1"));
    assert!(!pinned.shell_state.expanded_agent_helpers.contains("t2"));
    let pinned_lines = screen_lines(&draw_to(&mut pinned, 120, 40));
    assert!(pinned_lines.iter().any(|l| l.contains("pin-mid")));

    // Compact expanded sidebar.
    let mut compact = fold_reveal_app(
        vec![
            spaced_parent("t1", "cmp-root", "acme-shop", "working", 0),
            worker_node("t2", "cmp-mid", "t1", "working", 1),
            worker_node("t3", "cmp-blk", "t2", "blocked", 2),
        ],
        vec![],
        false,
        true,
        SidebarCollapsedModeConfig::Compact,
        false,
    );
    focus_and_toggle(&mut compact, "t3");
    assert!(compact.shell_state.expanded_agent_helpers.contains("t1"));
    assert!(!compact.shell_state.expanded_agent_helpers.contains("t2"));
    let compact_lines = screen_lines(&draw_to(&mut compact, 120, 40));
    assert!(compact_lines.iter().any(|l| l.contains("cmp-mid")));

    // Collapsed rail mode.
    let mut rail = fold_reveal_app(
        vec![
            spaced_parent("t1", "rail-root", "acme-shop", "working", 0),
            worker_node("t2", "rail-mid", "t1", "working", 1),
            worker_node("t3", "rail-blk", "t2", "blocked", 2),
        ],
        vec![],
        false,
        true,
        SidebarCollapsedModeConfig::Rail,
        true,
    );
    focus_and_toggle(&mut rail, "t3");
    assert!(rail.shell_state.expanded_agent_helpers.contains("t1"));
    assert!(!rail.shell_state.expanded_agent_helpers.contains("t2"));
    let _ = draw_to(&mut rail, 120, 40);
    assert!(rail.hit_map.agents.iter().any(|(_, id)| id == "t2"));

    // Remote endpoint isolation (`host-a`) + `fold_worker_helpers = false` guard.
    let mut remote = fold_reveal_app(
        vec![
            spaced_parent("t1", "local-root", "one", "working", 0),
            worker_node("t2", "local-mid", "t1", "working", 1),
            worker_node("t3", "local-blk", "t2", "blocked", 2),
            spaced_parent("host-a/r1", "rem-root", "two", "working", 0),
            worker_node("host-a/r2", "rem-mid", "host-a/r1", "working", 1),
            worker_node("host-a/r3", "rem-blk", "host-a/r2", "blocked", 2),
        ],
        vec![machine("host-a", "connected")],
        false,
        false,
        SidebarCollapsedModeConfig::Compact,
        false,
    );
    focus_and_toggle(&mut remote, "host-a/r3");
    let ep = ClientEndpointId::Remote("host-a".into());
    assert!(remote.shell_state.expanded_agent_helpers.is_empty());
    assert!(
        remote.shell_state.remote_expanded_agent_helpers[&ep].contains("host-a/r1"),
        "expected remote outermost folded ancestor `host-a/r1`, got {:?}",
        remote.shell_state.remote_expanded_agent_helpers
    );
    assert!(!remote.shell_state.remote_expanded_agent_helpers[&ep].contains("host-a/r2"));

    remote.shell.fold_worker_helpers = false;
    remote.shell_state.expanded_agent_helpers.clear();
    focus_and_toggle(&mut remote, "t3");
    assert!(remote.shell_state.expanded_agent_helpers.is_empty());
}
