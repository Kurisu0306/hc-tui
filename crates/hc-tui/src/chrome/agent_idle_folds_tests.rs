use super::*;

#[test]
fn idle_group_partitions_subtrees_suppresses_empty_spaces_and_handles_priority() {
    let mut cfg = shell_with(true, true);
    // Space `all-idle` has only idle agents -> header suppressed.
    // Space `mixed` has an idle parent WITH a Working helper -> whole subtree stays in main,
    // while standalone `i2` + all-idle subtree (`i_p -> i_c`) move to trailing `idle`.
    let items = [
        item("w_idle", Some("all-idle"), "only_idle", None, Idle),
        item("w_mix", Some("mixed"), "i_root", None, Idle),
        item("w_mix", Some("mixed"), "w_child", Some("i_root"), Working),
        item("w_mix", Some("mixed"), "i2", None, Idle),
        item("w_mix", Some("mixed"), "i_p", None, Idle),
        item("w_mix", Some("mixed"), "i_c", Some("i_p"), Idle),
    ];
    let collapsed = fold_panel_entries(&items, None, &cfg, &AgentFolds::empty());
    assert!(
        !collapsed
            .iter()
            .any(|e| matches!(e, FoldedEntry::Space { label, .. } if label == "all-idle")),
        "collapsed={collapsed:?}"
    );
    assert!(
        matches!(
            collapsed.first(),
            Some(FoldedEntry::Space { label, .. }) if label == "mixed"
        ),
        "collapsed={collapsed:?}"
    );
    assert!(
        matches!(
            collapsed.last(),
            Some(FoldedEntry::IdleHeader {
                count: 4,
                expanded: false,
                ..
            })
        ),
        "collapsed={collapsed:?}"
    );

    // Expanding `idle` renders the idle entries and folds `i_p`'s idle helper `i_c`.
    let mut folds = AgentFolds::empty();
    folds.idle_expanded = true;
    let expanded = fold_panel_entries(&items, None, &cfg, &folds);
    assert!(
        expanded.iter().any(|e| matches!(
            e,
            FoldedEntry::IdleHeader {
                count: 4,
                expanded: true,
                ..
            }
        )),
        "expanded={expanded:?}"
    );
    assert!(expanded.iter().any(|e| matches!(
        e,
        FoldedEntry::HelperSummary {
            parent_pane_id,
            hidden_count: 1,
            ..
        } if parent_pane_id == "i_p"
    )));

    // Priority sort partitions idle rows without nesting (so `i_root` is unnested and joins `idle`).
    cfg.agent_panel_sort = Priority;
    let prio = fold_panel_entries(&items, None, &cfg, &AgentFolds::empty());
    assert!(
        prio.iter()
            .any(|e| matches!(e, FoldedEntry::IdleHeader { count: 5, .. })),
        "prio={prio:?}"
    );

    // N == 0 omits idle header completely.
    let no_idle = [item("w1", Some("shop"), "a", None, Working)];
    let omitted = fold_panel_entries(&no_idle, None, &cfg, &AgentFolds::empty());
    assert!(
        !omitted
            .iter()
            .any(|e| matches!(e, FoldedEntry::IdleHeader { .. }))
    );
}

#[test]
fn reveal_plan_and_focus_enclosure_preserve_pure_render_and_expand_on_explicit_nav() {
    let mut snapshot = project_with_options(
        &view(
            vec![
                spaced_parent("p1", "working", "shop"),
                worker(("c1", "w-1"), "p1", Some("done"), "codex", 1),
                worker(("c2", "w-2"), "p1", Some("blocked"), "codex", 1),
                spaced_parent("idle1", "idle", "quiet"),
            ],
            vec![],
        ),
        None,
        NEST,
    )
    .snapshot;
    snapshot
        .agents
        .iter_mut()
        .find(|a| a.pane_id == "c1")
        .unwrap()
        .focused = true;
    let cfg = shell_with(true, true);
    let ordered = vec!["p1".into(), "c1".into(), "c2".into(), "idle1".into()];

    // Pure render marks enclosing folded parent & idle header without mutating saved state.
    let rows = panel_rows_with_folds(&snapshot, &cfg, &AgentFolds::empty());
    let summary: Vec<String> = rows
        .iter()
        .map(|row| match row {
            PanelRow::Space(header) => format!("S:{}", header.label),
            PanelRow::Agent(agent) => {
                format!("A:{}(hid={})", agent.pane_id, agent.hides_focused)
            }
            PanelRow::HelperSummary {
                parent_pane_id,
                hidden_count,
                ..
            } => format!("H:{parent_pane_id}+{hidden_count}"),
            PanelRow::PinnedHeader {
                count,
                contains_focused,
                ..
            } => format!("P:{count}(foc={contains_focused})"),
            PanelRow::IdleHeader {
                count,
                contains_focused,
                ..
            } => format!("I:{count}(foc={contains_focused})"),
        })
        .collect();
    assert!(
        matches!(
            rows.get(1),
            Some(PanelRow::Agent(row)) if row.pane_id == "p1" && row.hides_focused
        ),
        "rows={summary:?}"
    );

    // Focusing the folded idle agent marks `IdleHeader.contains_focused = true`.
    for agent in &mut snapshot.agents {
        agent.focused = agent.pane_id == "idle1";
    }
    let idle_rows = panel_rows_with_folds(&snapshot, &cfg, &AgentFolds::empty());
    assert!(idle_rows.iter().any(|row| matches!(
        row,
        PanelRow::IdleHeader {
            contains_focused: true,
            ..
        }
    )));

    // Navigating onto hidden non-Blocked helper `c1` plans expanding `p1`; onto peeking `Blocked` `c2` does not.
    let plan_hidden = reveal_plan_for_agent(&snapshot, None, &cfg, &ordered, "c1");
    assert_eq!(plan_hidden.ancestors_to_expand, vec!["p1"]);
    assert!(!plan_hidden.in_idle_group);
    let plan_blocked = reveal_plan_for_agent(&snapshot, None, &cfg, &ordered, "c2");
    assert!(plan_blocked.ancestors_to_expand.is_empty());
    let plan_idle = reveal_plan_for_agent(&snapshot, None, &cfg, &ordered, "idle1");
    assert!(plan_idle.in_idle_group);

    // Toggleable parent resolves parent for both child and parent itself, and None for standalone root.
    let empty_folds = crate::chrome::agent_folds::AgentFolds::empty();
    assert_eq!(
        toggleable_parent_for_pane(
            &snapshot,
            None,
            &cfg,
            &ordered,
            &crate::chrome::snapshot::ClientEndpointId::Local,
            &empty_folds,
            "p1",
        )
        .as_deref(),
        Some("p1")
    );
    assert_eq!(
        toggleable_parent_for_pane(
            &snapshot,
            None,
            &cfg,
            &ordered,
            &crate::chrome::snapshot::ClientEndpointId::Local,
            &empty_folds,
            "c1",
        )
        .as_deref(),
        Some("p1")
    );
    assert_eq!(
        toggleable_parent_for_pane(
            &snapshot,
            None,
            &cfg,
            &ordered,
            &crate::chrome::snapshot::ClientEndpointId::Local,
            &empty_folds,
            "idle1",
        ),
        None
    );
}
