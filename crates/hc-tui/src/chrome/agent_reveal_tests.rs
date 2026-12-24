//! Unit tests for `toggleable_parent_for_pane` across deep helper trees,
//! folded vs expanded intermediate states, remote endpoints, and guard rails.

use super::toggleable_parent_for_pane;
use crate::chrome::agent_folds::AgentFolds;
use crate::chrome::agent_tree_fixture::{NEST, config, worker};
use crate::chrome::agents::ordered_agent_pane_ids;
use crate::chrome::snapshot::{ClientEndpointId, ClientShellSnapshot};
use crate::config::AgentPanelSortConfig::{Priority, Spaces};
use crate::project::project_with_options;
use crate::sidebar::fixture::{agent, view};
use std::collections::{HashMap, HashSet};

fn spaced_root(
    id: &str,
    status: &str,
    space: &str,
    created_ms: u64,
) -> hc_proto::terminal::Terminal {
    let mut t = agent(id, status);
    t.name = Some(id.into());
    t.created_ms = created_ms;
    t.labels.insert("herdr.space".into(), space.into());
    t.labels.insert("herdr.tab".into(), "tab".into());
    t
}

fn snap_for(terms: Vec<hc_proto::terminal::Terminal>) -> ClientShellSnapshot {
    project_with_options(&view(terms, vec![]), Some("p1"), NEST).snapshot
}

fn folds_with<'a>(
    expanded_local: &'a HashSet<String>,
    expanded_remote: &'a HashMap<ClientEndpointId, HashSet<String>>,
    empty: &'a HashSet<String>,
    empty_remote: &'a HashMap<ClientEndpointId, HashSet<String>>,
) -> AgentFolds<'a> {
    AgentFolds {
        local: empty,
        remote: empty_remote,
        expanded_helpers_local: expanded_local,
        expanded_helpers_remote: expanded_remote,
        idle_expanded: false,
        pinned_local: empty,
        pinned_remote: empty_remote,
        pinned_expanded: true,
        filter: None,
    }
}

#[test]
fn toggleable_parent_targets_outermost_folded_ancestor_through_deep_chains() {
    let snapshot = snap_for(vec![
        spaced_root("p1", "working", "shop", 0),
        worker(("m1", "m1"), "p1", Some("working"), "codex", 1),
        worker(("d1", "d1"), "m1", Some("working"), "codex", 2),
        worker(("b4", "b4"), "d1", Some("blocked"), "codex", 3),
        worker(("s1", "s1"), "p1", Some("working"), "codex", 4),
        worker(("b_sib", "b_sib"), "s1", Some("blocked"), "codex", 5),
        spaced_root("solo", "working", "other", 6),
    ]);
    let mut cfg = config(Spaces, true);
    cfg.fold_worker_helpers = true;
    let ordered = ordered_agent_pane_ids(&snapshot, Spaces);
    let ep = ClientEndpointId::Local;
    let empty = HashSet::new();
    let empty_remote = HashMap::new();

    let resolve = |expanded: &HashSet<String>, pane: &str| {
        let folds = folds_with(expanded, &empty_remote, &empty, &empty_remote);
        toggleable_parent_for_pane(&snapshot, None, &cfg, &ordered, &ep, &folds, pane)
    };

    // Standalone root has no children and no parent.
    assert_eq!(resolve(&empty, "solo"), None);

    // 2-, 3-, and 4-level descendants inside folded root `p1` all target `p1`.
    assert_eq!(resolve(&empty, "m1").as_deref(), Some("p1"));
    assert_eq!(resolve(&empty, "b4").as_deref(), Some("p1"));
    assert_eq!(resolve(&empty, "b_sib").as_deref(), Some("p1"));

    // Pre-expanded intermediate `m1` or `d1` does not mask folded outer root `p1`.
    let mid_only = HashSet::from(["m1".to_string(), "d1".to_string()]);
    assert_eq!(resolve(&mid_only, "b4").as_deref(), Some("p1"));

    // Stepping down: `p1` open -> `m1`; `p1,m1` open -> `d1`; all open -> collapse `d1`.
    let p1_open = HashSet::from(["p1".to_string()]);
    assert_eq!(resolve(&p1_open, "b4").as_deref(), Some("m1"));
    assert_eq!(resolve(&p1_open, "b_sib").as_deref(), Some("s1"));

    let p1_m1_open = HashSet::from(["p1".to_string(), "m1".to_string()]);
    assert_eq!(resolve(&p1_m1_open, "b4").as_deref(), Some("d1"));

    let all_open = HashSet::from(["p1".to_string(), "m1".to_string(), "d1".to_string()]);
    assert_eq!(resolve(&all_open, "b4").as_deref(), Some("d1"));
    assert_eq!(resolve(&all_open, "d1").as_deref(), Some("d1"));
}

#[test]
fn toggleable_parent_on_peeking_blocked_node_with_child_checks_outer_folds_first() {
    let snapshot = snap_for(vec![
        spaced_root("p1", "working", "shop", 0),
        worker(("m1", "m1"), "p1", Some("working"), "codex", 1),
        worker(("b1", "b1"), "m1", Some("blocked"), "codex", 2),
        worker(("w1", "w1"), "b1", Some("working"), "codex", 3),
    ]);
    let mut cfg = config(Spaces, true);
    cfg.fold_worker_helpers = true;
    let ordered = ordered_agent_pane_ids(&snapshot, Spaces);
    let ep = ClientEndpointId::Local;
    let empty = HashSet::new();
    let empty_remote = HashMap::new();

    let resolve = |expanded: &HashSet<String>| {
        let folds = folds_with(expanded, &empty_remote, &empty, &empty_remote);
        toggleable_parent_for_pane(&snapshot, None, &cfg, &ordered, &ep, &folds, "b1")
    };

    assert_eq!(resolve(&empty).as_deref(), Some("p1"));
    assert_eq!(
        resolve(&HashSet::from(["p1".into()])).as_deref(),
        Some("m1")
    );
    assert_eq!(
        resolve(&HashSet::from(["p1".into(), "m1".into()])).as_deref(),
        Some("b1")
    );
}

#[test]
fn toggleable_parent_respects_remote_isolation_guards_view_filter_and_priority_sort() {
    let snapshot = snap_for(vec![
        spaced_root("p1", "working", "shop", 0),
        worker(("m1", "m1"), "p1", Some("working"), "codex", 1),
        worker(("b3", "b3"), "m1", Some("blocked"), "codex", 2),
    ]);
    let mut cfg = config(Spaces, false);
    cfg.fold_worker_helpers = true;
    let ordered = ordered_agent_pane_ids(&snapshot, Spaces);
    let remote_ep = ClientEndpointId::Remote("host-a".into());
    let empty = HashSet::new();
    let empty_remote = HashMap::new();

    // Local expansion never leaks into remote endpoint's fold resolution.
    let local_open = HashSet::from(["p1".to_string()]);
    let local_only_folds = folds_with(&local_open, &empty_remote, &empty, &empty_remote);
    assert_eq!(
        toggleable_parent_for_pane(
            &snapshot,
            None,
            &cfg,
            &ordered,
            &remote_ep,
            &local_only_folds,
            "b3",
        )
        .as_deref(),
        Some("p1")
    );

    // Expanding `p1` for `host-a` advances remote target to `m1`.
    let remote_open = HashMap::from([(remote_ep.clone(), HashSet::from(["p1".to_string()]))]);
    let remote_folds = folds_with(&empty, &remote_open, &empty, &empty_remote);
    assert_eq!(
        toggleable_parent_for_pane(
            &snapshot,
            None,
            &cfg,
            &ordered,
            &remote_ep,
            &remote_folds,
            "b3",
        )
        .as_deref(),
        Some("m1")
    );

    // Guards: view filter active, Priority sort (flat), helper folding off, or nesting off -> `None`.
    assert_eq!(
        toggleable_parent_for_pane(
            &snapshot,
            Some("blocked"),
            &cfg,
            &ordered,
            &remote_ep,
            &remote_folds,
            "b3",
        ),
        None
    );

    cfg.agent_panel_sort = Priority;
    let ordered_priority = ordered_agent_pane_ids(&snapshot, Priority);
    assert_eq!(
        toggleable_parent_for_pane(
            &snapshot,
            None,
            &cfg,
            &ordered_priority,
            &remote_ep,
            &remote_folds,
            "b3",
        ),
        None
    );

    cfg.agent_panel_sort = Spaces;
    cfg.fold_worker_helpers = false;
    assert_eq!(
        toggleable_parent_for_pane(
            &snapshot,
            None,
            &cfg,
            &ordered,
            &remote_ep,
            &remote_folds,
            "b3",
        ),
        None
    );

    cfg.fold_worker_helpers = true;
    cfg.nest_worker_terminals = false;
    assert_eq!(
        toggleable_parent_for_pane(
            &snapshot,
            None,
            &cfg,
            &ordered,
            &remote_ep,
            &remote_folds,
            "b3",
        ),
        None
    );
}
