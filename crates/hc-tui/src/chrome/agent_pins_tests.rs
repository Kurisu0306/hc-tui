use super::*;
use crate::chrome::agent_pins::effective_pin_target;
use crate::chrome::agent_reveal::reveal_plan_for_agent_with_folds;
use crate::chrome::agents::ordered_agent_pane_ids;
use crate::sidebar::fixture::term;
use hc_proto::terminal::Terminal;

fn nested_worker(address: &str, status: &str, parent: &str, created_ms: u64) -> Terminal {
    worker(
        (address, address),
        parent,
        Some(status),
        "codex",
        created_ms,
    )
}

#[test]
fn opt_in_gate_ignores_prepopulated_pins_and_effective_target() {
    let items = [
        item("w1", Some("shop"), "i1", None, Idle),
        item("w1", Some("shop"), "w_lead", None, Working),
    ];
    let mut pinned = HashSet::new();
    pinned.insert("i1".to_owned());
    let mut folds = AgentFolds::empty();
    folds.pinned_local = &pinned;
    folds.pinned_expanded = false;

    let mut off = shell_with(true, true);
    off.pinned_agents = false;
    let baseline = fold_panel_entries(&items, None, &off, &AgentFolds::empty());
    let with_saved = fold_panel_entries(&items, None, &off, &folds);
    assert_eq!(baseline, with_saved);
    assert!(
        !with_saved
            .iter()
            .any(|e| matches!(e, FoldedEntry::PinnedHeader { .. }))
    );

    let snapshot = project_with_options(
        &view(vec![spaced_parent("i1", "idle", "shop")], vec![]),
        None,
        NEST,
    )
    .snapshot;
    let ordered = vec!["i1".to_owned()];
    assert_eq!(
        effective_pin_target(&snapshot, None, &off, &ordered, "i1"),
        None
    );
}

#[test]
fn pinned_takes_precedence_over_idle_suppresses_orphaned_spaces_and_ignores_stale_ids() {
    let mut cfg = shell_with(true, true);
    cfg.pinned_agents = true;
    let items = [
        item("w_pinned", Some("only-pinned"), "i_root", None, Idle),
        item(
            "w_pinned",
            Some("only-pinned"),
            "i_child",
            Some("i_root"),
            Idle,
        ),
        item("w_main", Some("main"), "a1", None, Working),
        item("w_main", Some("main"), "i_idle", None, Idle),
    ];
    let mut pinned = HashSet::new();
    pinned.insert("i_root".to_owned());
    pinned.insert("stale-missing".to_owned());
    let mut folds = AgentFolds::empty();
    folds.pinned_local = &pinned;

    let entries = fold_panel_entries(&items, None, &cfg, &folds);
    // Count excludes stale id; all-Idle pinned subtree stays in pinned, not idle.
    assert!(matches!(
        entries.first(),
        Some(FoldedEntry::PinnedHeader {
            count: 2,
            expanded: true,
            gap: false,
            contains_focused: false,
        })
    ));
    assert!(entries.iter().any(|e| matches!(
        e,
        FoldedEntry::HelperSummary {
            parent_pane_id,
            hidden_count: 1,
            ..
        } if parent_pane_id == "i_root"
    )));
    // Orphaned `only-pinned` space is suppressed; `main` gets leading gap; `idle` only gets `i_idle`.
    assert!(
        !entries
            .iter()
            .any(|e| matches!(e, FoldedEntry::Space { label, .. } if label == "only-pinned"))
    );
    assert!(entries.iter().any(|e| matches!(
        e,
        FoldedEntry::Space {
            label,
            gap: true,
            ..
        } if label == "main"
    )));
    assert!(matches!(
        entries.last(),
        Some(FoldedEntry::IdleHeader {
            count: 1,
            expanded: false,
            gap: true,
            ..
        })
    ));

    // Only stale pinned IDs -> omit PinnedHeader altogether.
    let mut only_stale = HashSet::new();
    only_stale.insert("gone".to_owned());
    let stale_folds = AgentFolds {
        pinned_local: &only_stale,
        ..AgentFolds::empty()
    };
    let no_pinned = fold_panel_entries(&items, None, &cfg, &stale_folds);
    assert!(
        !no_pinned
            .iter()
            .any(|e| matches!(e, FoldedEntry::PinnedHeader { .. }))
    );
}

#[test]
fn collapsed_pinned_focus_cue_peek_through_view_filter_and_multi_endpoint_isolation() {
    let mut cfg = shell_with(true, false);
    cfg.pinned_agents = true;
    let ep_a = ClientEndpointId::Local;
    let ep_b = ClientEndpointId::Remote("host-b".into());
    let mut items = [
        FoldInput {
            endpoint_id: ep_a.clone(),
            ..item("w1", Some("shop"), "p1", None, Working)
        },
        FoldInput {
            endpoint_id: ep_a.clone(),
            ..item("w1", Some("shop"), "h_blk", Some("p1"), Blocked)
        },
        FoldInput {
            endpoint_id: ep_a,
            ..item("w1", Some("shop"), "h_done", Some("p1"), Done)
        },
        FoldInput {
            endpoint_id: ep_b.clone(),
            ..item("w1", Some("shop"), "p1", None, Working)
        },
    ];
    items[2].focused = true;

    let mut local_pins = HashSet::new();
    local_pins.insert("p1".to_owned());
    let folds_collapsed = AgentFolds {
        pinned_local: &local_pins,
        pinned_expanded: false,
        ..AgentFolds::empty()
    };
    let collapsed = fold_panel_entries(&items, None, &cfg, &folds_collapsed);
    assert!(matches!(
        collapsed.first(),
        Some(FoldedEntry::PinnedHeader {
            count: 3,
            expanded: false,
            contains_focused: true,
            ..
        })
    ));
    // Remote `p1` with identical id on `host-b` was NOT pinned; stays in main under `shop`.
    assert!(matches!(
        collapsed.get(1),
        Some(FoldedEntry::Space {
            endpoint_id: ClientEndpointId::Remote(_),
            gap: true,
            ..
        })
    ));

    // Expanded pinned preserves `Blocked` peek-through and folds non-Blocked helpers.
    let folds_open = AgentFolds {
        pinned_local: &local_pins,
        pinned_expanded: true,
        ..AgentFolds::empty()
    };
    let open = fold_panel_entries(&items, None, &cfg, &folds_open);
    assert!(
        open.iter()
            .any(|e| matches!(e, FoldedEntry::Agent { input_index: 1, .. }))
    );
    assert!(
        !open
            .iter()
            .any(|e| matches!(e, FoldedEntry::Agent { input_index: 2, .. }))
    );
    assert!(open.iter().any(|e| matches!(
        e,
        FoldedEntry::HelperSummary {
            parent_pane_id,
            hidden_count: 1,
            ..
        } if parent_pane_id == "p1"
    )));

    // View filter bypasses pinned header.
    let filtered = fold_panel_entries(&items, Some("blocked"), &cfg, &folds_open);
    assert!(
        !filtered
            .iter()
            .any(|e| matches!(e, FoldedEntry::PinnedHeader { .. }))
    );
}

#[test]
fn effective_pin_target_normalizes_nested_vs_flat_and_reveal_plans_inside_pinned() {
    let mut cfg = shell_with(true, true);
    cfg.pinned_agents = true;
    let shell_pane = term("sh1");
    let terms = vec![
        spaced_parent("p1", "idle", "shop"),
        nested_worker("c1", "idle", "p1", 1),
        nested_worker("c2", "blocked", "p1", 2),
        spaced_parent("solo", "working", "ops"),
        shell_pane,
    ];
    let snapshot = project_with_options(&view(terms, vec![]), None, NEST).snapshot;
    let ordered = ordered_agent_pane_ids(&snapshot, Spaces);

    // Nested -> child maps to enclosing depth-0 root `p1`; non-agent/missing -> None.
    assert_eq!(
        effective_pin_target(&snapshot, None, &cfg, &ordered, "c1").as_deref(),
        Some("p1")
    );
    assert_eq!(
        effective_pin_target(&snapshot, None, &cfg, &ordered, "solo").as_deref(),
        Some("solo")
    );
    assert_eq!(
        effective_pin_target(&snapshot, None, &cfg, &ordered, "sh1"),
        None
    );
    assert_eq!(
        effective_pin_target(&snapshot, None, &cfg, &ordered, "missing"),
        None
    );
    assert_eq!(
        effective_pin_target(&snapshot, Some("blocked"), &cfg, &ordered, "c1"),
        None
    );

    // Flat (`nest_worker_terminals = false` or Priority sort) -> row's own pane_id.
    let mut flat_cfg = cfg.clone();
    flat_cfg.nest_worker_terminals = false;
    assert_eq!(
        effective_pin_target(&snapshot, None, &flat_cfg, &ordered, "c1").as_deref(),
        Some("c1")
    );

    // Reveal plan when `p1` is pinned: evaluates `in_pinned_group` before `in_idle_group`,
    // plans expanding `p1` for hidden child `c1`, and leaves non-Blocked siblings folded for `c2`.
    let mut pinned = HashSet::new();
    pinned.insert("p1".to_owned());
    let folds = AgentFolds {
        pinned_local: &pinned,
        pinned_expanded: false,
        ..AgentFolds::empty()
    };
    let hidden_plan = reveal_plan_for_agent_with_folds(
        &snapshot,
        None,
        &cfg,
        &ordered,
        &ClientEndpointId::Local,
        &folds,
        "c1",
    );
    assert!(hidden_plan.in_pinned_group);
    assert!(!hidden_plan.in_idle_group);
    assert_eq!(hidden_plan.ancestors_to_expand, vec!["p1"]);

    let blocked_plan = reveal_plan_for_agent_with_folds(
        &snapshot,
        None,
        &cfg,
        &ordered,
        &ClientEndpointId::Local,
        &folds,
        "c2",
    );
    assert!(blocked_plan.in_pinned_group);
    assert!(!blocked_plan.in_idle_group);
    assert!(blocked_plan.ancestors_to_expand.is_empty());
}
