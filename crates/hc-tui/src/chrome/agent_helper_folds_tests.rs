use std::collections::{HashMap, HashSet};

use crate::chrome::agent_folds::AgentFolds;
use crate::chrome::agent_helper_folds::{FoldInput, FoldedEntry, fold_panel_entries};
use crate::chrome::agent_nesting::tree_lines;
use crate::chrome::agent_reveal::{reveal_plan_for_agent, toggleable_parent_for_pane};
use crate::chrome::agent_rows::{PanelRow, panel_rows_with_folds};
use crate::chrome::agent_tree_fixture::{NEST, config, plan_terminals, worker};
use crate::chrome::snapshot::ClientEndpointId;
use crate::chrome::status::AgentStatus::{self, Blocked, Done, Idle, Waiting, Working};
use crate::config::AgentPanelSortConfig::{Priority, Spaces};
use crate::project::project_with_options;
use crate::sidebar::fixture::{agent, view};

fn shell_with(fold_helpers: bool, fold_idle: bool) -> crate::chrome::ClientShellConfig {
    let mut cfg = config(Spaces, true);
    cfg.fold_worker_helpers = fold_helpers;
    cfg.fold_idle_agents = fold_idle;
    cfg
}

fn spaced_parent(pane_id: &str, status: &str, space: &str) -> hc_proto::terminal::Terminal {
    let mut term = agent(pane_id, status);
    term.name = Some(pane_id.into());
    term.labels.insert("herdr.space".into(), space.into());
    term
}

fn item<'a>(
    ws: &'a str,
    space_label: Option<&'a str>,
    pane: &'a str,
    parent: Option<&'a str>,
    status: AgentStatus,
) -> FoldInput<'a> {
    FoldInput {
        endpoint_id: ClientEndpointId::Local,
        workspace_id: ws,
        space_label,
        pane_id: pane,
        parent,
        status,
        focused: false,
    }
}

#[test]
fn flags_off_match_legacy_tree_without_summary_or_idle_header() {
    let snapshot = project_with_options(&view(plan_terminals(), vec![]), Some("t1"), NEST).snapshot;
    let cfg = shell_with(false, false);
    let rows = panel_rows_with_folds(&snapshot, &cfg, &AgentFolds::empty());
    assert!(!rows.iter().any(|row| matches!(
        row,
        PanelRow::HelperSummary { .. } | PanelRow::IdleHeader { .. }
    )));
    for row in &rows {
        if let PanelRow::Agent(agent_row) = row {
            assert_eq!(agent_row.parent_toggle, None);
        }
    }
    let legacy = super::super::agent_rows::panel_rows(&snapshot, &cfg, &HashSet::new());
    assert_eq!(rows.len(), legacy.len());
}

#[test]
fn folded_parent_shows_singular_and_plural_helper_summary_by_default() {
    let single = [
        item("w1", Some("shop"), "p1", None, Working),
        item("w1", Some("shop"), "c1", Some("p1"), Done),
    ];
    let cfg = shell_with(true, false);
    let entries = fold_panel_entries(&single, None, &cfg, &AgentFolds::empty());
    assert!(matches!(
        entries.as_slice(),
        [
            FoldedEntry::Agent {
                input_index: 0,
                parent_toggle: None,
                ..
            },
            FoldedEntry::HelperSummary {
                hidden_count: 1,
                parent_pane_id,
                ..
            },
        ] if parent_pane_id == "p1"
    ));

    let snapshot = project_with_options(
        &view(
            vec![
                spaced_parent("p1", "working", "shop"),
                worker(("c1", "helper-1"), "p1", Some("done"), "codex", 1),
                worker(("c2", "helper-2"), "p1", Some("waiting"), "codex", 1),
            ],
            vec![],
        ),
        Some("p1"),
        NEST,
    )
    .snapshot;
    let rows = panel_rows_with_folds(&snapshot, &cfg, &AgentFolds::empty());
    assert!(matches!(
        rows.last(),
        Some(PanelRow::HelperSummary {
            hidden_count: 2,
            ..
        })
    ));
}

#[test]
fn blocked_peek_through_reparents_multilevel_with_coherent_connectors() {
    // P(Working) -> [Done(hidden), H1(Working, hidden) -> B_grandchild(Blocked), B2(Blocked) -> [Working(hidden), B3(Blocked)]]
    let items = [
        item("w1", Some("shop"), "p", None, Working),
        item("w1", Some("shop"), "d", Some("p"), Done),
        item("w1", Some("shop"), "h1", Some("p"), Working),
        item("w1", Some("shop"), "b_gc", Some("h1"), Blocked),
        item("w1", Some("shop"), "b2", Some("p"), Blocked),
        item("w1", Some("shop"), "w3", Some("b2"), Working),
        item("w1", Some("shop"), "b3", Some("b2"), Blocked),
    ];
    let cfg = shell_with(true, false);
    let entries = fold_panel_entries(&items, None, &cfg, &AgentFolds::empty());
    let summary = entries
        .iter()
        .filter_map(|e| match e {
            FoldedEntry::Agent {
                input_index,
                levels,
                parent_toggle,
                ..
            } => Some(format!(
                "{}:{}:t={:?}",
                items[*input_index].pane_id,
                tree_lines(levels, true),
                parent_toggle
            )),
            FoldedEntry::HelperSummary {
                hidden_count,
                levels,
                ..
            } => Some(format!("+{hidden_count}:{}", tree_lines(levels, true))),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        summary,
        vec![
            "p::t=None",
            "b_gc:├ :t=None",
            "b2:├ :t=None",
            "b3:│ └ :t=None",
            "+3:└ ",
        ]
    );
}

#[test]
fn all_blocked_folded_parent_omits_summary_and_shows_collapsed_chevron() {
    let items = [
        item("w1", Some("shop"), "p", None, Working),
        item("w1", Some("shop"), "b1", Some("p"), Blocked),
    ];
    let cfg = shell_with(true, false);
    let entries = fold_panel_entries(&items, None, &cfg, &AgentFolds::empty());
    assert!(matches!(
        entries.as_slice(),
        [
            FoldedEntry::Agent {
                parent_toggle: Some(false),
                ..
            },
            FoldedEntry::Agent {
                input_index: 1,
                parent_toggle: None,
                ..
            },
        ]
    ));

    // When `b1` resolves to `Done`, it folds into `+1 helper`.
    let resolved = [
        item("w1", Some("shop"), "p", None, Working),
        item("w1", Some("shop"), "b1", Some("p"), Done),
    ];
    let entries_resolved = fold_panel_entries(&resolved, None, &cfg, &AgentFolds::empty());
    assert!(matches!(
        entries_resolved.as_slice(),
        [
            FoldedEntry::Agent {
                parent_toggle: None,
                ..
            },
            FoldedEntry::HelperSummary {
                hidden_count: 1,
                ..
            },
        ]
    ));
}

#[test]
fn expanded_parent_keeps_toggle_and_spawning_helper_leaves_folded_parent_folded() {
    let cfg = shell_with(true, false);
    let mut expanded_local = HashSet::new();
    expanded_local.insert("p_open".to_owned());
    let expanded_remote = HashMap::new();
    let empty_remote = HashMap::new();
    let folds = AgentFolds {
        local: &HashSet::new(),
        remote: &empty_remote,
        expanded_helpers_local: &expanded_local,
        expanded_helpers_remote: &expanded_remote,
        idle_expanded: false,
        pinned_local: &HashSet::new(),
        pinned_remote: &empty_remote,
        pinned_expanded: true,
        filter: None,
    };
    let items = [
        item("w1", Some("shop"), "p_open", None, Working),
        item("w1", Some("shop"), "c1", Some("p_open"), Working),
        item("w1", Some("shop"), "p_closed", None, Working),
        item("w1", Some("shop"), "c2", Some("p_closed"), Working),
        item("w1", Some("shop"), "c3", Some("p_closed"), Waiting),
    ];
    let entries = fold_panel_entries(&items, None, &cfg, &folds);
    assert!(entries.iter().any(|e| matches!(
        e,
        FoldedEntry::Agent {
            input_index: 0,
            parent_toggle: Some(true),
            ..
        }
    )));
    assert!(
        entries
            .iter()
            .any(|e| matches!(e, FoldedEntry::Agent { input_index: 1, .. }))
    );
    assert!(entries.iter().any(|e| matches!(
        e,
        FoldedEntry::HelperSummary {
            parent_pane_id,
            hidden_count: 2,
            ..
        } if parent_pane_id == "p_closed"
    )));
}

#[test]
fn remote_helper_expansion_is_isolated_per_endpoint() {
    let cfg = shell_with(true, false);
    let ep_a = ClientEndpointId::Local;
    let ep_b = ClientEndpointId::Remote("host-b".into());
    let items = [
        FoldInput {
            endpoint_id: ep_a.clone(),
            ..item("w1", Some("shop"), "p1", None, Working)
        },
        FoldInput {
            endpoint_id: ep_a,
            ..item("w1", Some("shop"), "c1", Some("p1"), Working)
        },
        FoldInput {
            endpoint_id: ep_b.clone(),
            ..item("w1", Some("shop"), "p1", None, Working)
        },
        FoldInput {
            endpoint_id: ep_b.clone(),
            ..item("w1", Some("shop"), "c2", Some("p1"), Working)
        },
    ];
    let mut expanded_remote = HashMap::new();
    let mut b_set = HashSet::new();
    b_set.insert("p1".to_owned());
    expanded_remote.insert(ep_b.clone(), b_set);
    let empty_remote = HashMap::new();
    let folds = AgentFolds {
        local: &HashSet::new(),
        remote: &empty_remote,
        expanded_helpers_local: &HashSet::new(),
        expanded_helpers_remote: &expanded_remote,
        idle_expanded: false,
        pinned_local: &HashSet::new(),
        pinned_remote: &empty_remote,
        pinned_expanded: true,
        filter: None,
    };
    let entries = fold_panel_entries(&items, None, &cfg, &folds);
    assert!(entries.iter().any(|e| matches!(
        e,
        FoldedEntry::HelperSummary {
            endpoint_id: ClientEndpointId::Local,
            hidden_count: 1,
            ..
        }
    )));
    assert!(!entries.iter().any(|e| matches!(
        e,
        FoldedEntry::HelperSummary {
            endpoint_id: ClientEndpointId::Remote(_),
            ..
        }
    )));
    assert!(
        entries
            .iter()
            .any(|e| matches!(e, FoldedEntry::Agent { input_index: 3, .. }))
    );
}

#[test]
fn helper_folding_and_idle_group_respect_guards_and_bad_parent_trees() {
    // View filter disables both helper folding and idle grouping.
    let items = [
        item("w1", Some("shop"), "p1", None, Working),
        item("w1", Some("shop"), "c1", Some("p1"), Done),
        item("w1", Some("shop"), "i1", None, Idle),
    ];
    let cfg = shell_with(true, true);
    let filtered = fold_panel_entries(&items, Some("blocked"), &cfg, &AgentFolds::empty());
    assert!(!filtered.iter().any(|e| matches!(
        e,
        FoldedEntry::HelperSummary { .. } | FoldedEntry::IdleHeader { .. }
    )));

    // `nest_worker_terminals = false` disables helper folding while keeping idle group.
    let mut no_nest = cfg.clone();
    no_nest.nest_worker_terminals = false;
    let flat = fold_panel_entries(&items, None, &no_nest, &AgentFolds::empty());
    assert!(
        !flat
            .iter()
            .any(|e| matches!(e, FoldedEntry::HelperSummary { .. }))
    );
    assert!(
        flat.iter()
            .any(|e| matches!(e, FoldedEntry::IdleHeader { count: 1, .. }))
    );

    // Cycle, missing parent, duplicate pane id, out-of-order parent never panic.
    let broken = [
        item("w1", Some("shop"), "a", Some("b"), Working),
        item("w1", Some("shop"), "b", Some("a"), Done),
        item("w1", Some("shop"), "c", Some("missing"), Waiting),
        item("w1", Some("shop"), "a", None, Idle),
    ];
    let safe = fold_panel_entries(&broken, None, &cfg, &AgentFolds::empty());
    assert!(!safe.is_empty());
}

#[path = "agent_idle_folds_tests.rs"]
mod idle_tests;
#[path = "agent_pins_tests.rs"]
mod pins_tests;
