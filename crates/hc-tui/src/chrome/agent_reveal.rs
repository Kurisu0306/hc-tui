//! Explicit navigation unfold planning and active parent lookup for
//! worker-helper folding and the collapsible `idle` group.

use super::agent_folds::{AgentFolds, agent_panel_nests_workers};
use super::agent_pins::{ordered_agents_and_depths, subtree_bounds};
use super::snapshot::{ClientEndpointId, ClientShellSnapshot};
use super::status::AgentStatus;

/// What needs unfolding to make a target agent visible during explicit
/// navigation.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct RevealPlan {
    pub ancestors_to_expand: Vec<String>,
    pub in_pinned_group: bool,
    pub in_idle_group: bool,
}

/// Determine whether explicit navigation onto `pane_id` requires expanding
/// the `idle` group and/or folded ancestor parent rows in `snapshot`.
#[cfg(test)]
pub(crate) fn reveal_plan_for_agent(
    snapshot: &ClientShellSnapshot,
    view_label: Option<&str>,
    config: &super::ClientShellConfig,
    ordered_pane_ids: &[String],
    pane_id: &str,
) -> RevealPlan {
    reveal_plan_with_pin_context(
        snapshot,
        view_label,
        config,
        ordered_pane_ids,
        pane_id,
        None,
    )
}

/// Determine whether explicit navigation onto `pane_id` requires expanding
/// the `pinned` group, `idle` group, and/or folded ancestor parent rows in
/// `snapshot`.
pub(crate) fn reveal_plan_for_agent_with_folds(
    snapshot: &ClientShellSnapshot,
    view_label: Option<&str>,
    config: &super::ClientShellConfig,
    ordered_pane_ids: &[String],
    endpoint_id: &ClientEndpointId,
    folds: &AgentFolds<'_>,
    pane_id: &str,
) -> RevealPlan {
    reveal_plan_with_pin_context(
        snapshot,
        view_label,
        config,
        ordered_pane_ids,
        pane_id,
        Some((endpoint_id, folds)),
    )
}

fn reveal_plan_with_pin_context(
    snapshot: &ClientShellSnapshot,
    view_label: Option<&str>,
    config: &super::ClientShellConfig,
    ordered_pane_ids: &[String],
    pane_id: &str,
    pin_context: Option<(&ClientEndpointId, &AgentFolds<'_>)>,
) -> RevealPlan {
    let nest = agent_panel_nests_workers(config, view_label);
    let fold_helpers = config.fold_worker_helpers && nest;
    let show_pinned = config.pinned_agents && view_label.is_none();
    let fold_idle = config.fold_idle_agents && view_label.is_none();
    if !fold_helpers && !show_pinned && !fold_idle {
        return RevealPlan::default();
    }

    let (ordered_agents, raw_depths) = ordered_agents_and_depths(snapshot, ordered_pane_ids, nest);
    let Some(pos) = ordered_agents
        .iter()
        .position(|agent| agent.pane_id == pane_id)
    else {
        return RevealPlan::default();
    };

    let (sub_start, sub_end) = subtree_bounds(&ordered_agents, &raw_depths, nest, pos);
    let in_pinned_group = show_pinned
        && pin_context
            .is_some_and(|(ep, folds)| folds.is_pinned(ep, &ordered_agents[sub_start].pane_id));
    let in_idle_group = !in_pinned_group
        && fold_idle
        && ordered_agents[sub_start..sub_end]
            .iter()
            .all(|agent| agent.agent_status == AgentStatus::Idle);

    let ancestors_to_expand = if fold_helpers
        && raw_depths[pos] > 0
        && !ordered_agents[pos].agent_status.needs_attention()
    {
        enclosing_ancestors(&ordered_agents, &raw_depths, pos)
    } else {
        Vec::new()
    };

    RevealPlan {
        ancestors_to_expand,
        in_pinned_group,
        in_idle_group,
    }
}

/// Strict same-workspace enclosing ancestors of `pos`, ordered outermost-first.
fn enclosing_ancestors(
    ordered_agents: &[&super::snapshot::ClientShellAgent],
    depths: &[usize],
    pos: usize,
) -> Vec<String> {
    let target_ws = ordered_agents[pos].workspace_id.as_str();
    let mut ancestors = Vec::new();
    let mut want_depth = depths[pos];
    let mut cursor = pos;
    while want_depth > 0 && cursor > 0 {
        cursor -= 1;
        if ordered_agents[cursor].workspace_id != target_ws {
            break;
        }
        if depths[cursor] < want_depth {
            ancestors.push(ordered_agents[cursor].pane_id.clone());
            want_depth = depths[cursor];
        }
    }
    ancestors.reverse();
    ancestors
}

/// Resolve the parent pane id whose nested helpers should be toggled for the
/// active/focused `target_pane_id` on `snapshot`: the outermost currently
/// folded same-workspace ancestor if any enclosing ancestor is folded, else
/// `target_pane_id` itself if it currently has >= 1 nested child in rendered
/// space order, else its nearest enclosing parent.
pub(crate) fn toggleable_parent_for_pane(
    snapshot: &ClientShellSnapshot,
    view_label: Option<&str>,
    config: &super::ClientShellConfig,
    ordered_pane_ids: &[String],
    endpoint_id: &ClientEndpointId,
    folds: &AgentFolds<'_>,
    target_pane_id: &str,
) -> Option<String> {
    if !config.fold_worker_helpers || !agent_panel_nests_workers(config, view_label) {
        return None;
    }
    let (ordered_agents, depths) = ordered_agents_and_depths(snapshot, ordered_pane_ids, true);
    let pos = ordered_agents
        .iter()
        .position(|agent| agent.pane_id == target_pane_id)?;
    let ancestors = enclosing_ancestors(&ordered_agents, &depths, pos);
    if let Some(folded_ancestor) = ancestors
        .iter()
        .find(|pane_id| !folds.is_helper_expanded(endpoint_id, pane_id))
    {
        return Some(folded_ancestor.clone());
    }
    let target_ws = ordered_agents[pos].workspace_id.as_str();
    let has_child = ordered_agents
        .get(pos + 1)
        .is_some_and(|next| next.workspace_id == target_ws && depths[pos + 1] > depths[pos]);
    if has_child {
        return Some(ordered_agents[pos].pane_id.clone());
    }
    ancestors.into_iter().last()
}

#[cfg(test)]
#[path = "agent_reveal_tests.rs"]
mod tests;
