//! Subtree-aware `pinned` group partitioning and normalized pin-target
//! resolution shared across expanded sidebar projections and actions.

use super::agent_folds::{AgentFolds, agent_panel_nests_workers};
use super::agent_helper_folds::FoldInput;
use super::snapshot::{ClientShellAgent, ClientShellSnapshot};

/// Partition ordered panel items into top `pinned` indices and remaining
/// unpinned indices, preserving depth-0 subtree boundaries when `nest` is true.
pub(super) fn partition_pinned_subtrees(
    items: &[FoldInput<'_>],
    raw_depths: &[usize],
    nest: bool,
    folds: &AgentFolds<'_>,
) -> (Vec<usize>, Vec<usize>) {
    let mut pinned_indices = Vec::new();
    let mut unpinned_indices = Vec::new();
    let mut cursor = 0;
    while cursor < items.len() {
        let start = cursor;
        let ep = &items[start].endpoint_id;
        let ws = items[start].workspace_id;
        cursor += 1;
        if nest {
            while cursor < items.len()
                && items[cursor].endpoint_id == *ep
                && items[cursor].workspace_id == ws
                && raw_depths[cursor] > 0
            {
                cursor += 1;
            }
        }
        if folds.is_pinned(ep, items[start].pane_id) {
            pinned_indices.extend(start..cursor);
        } else {
            unpinned_indices.extend(start..cursor);
        }
    }
    (pinned_indices, unpinned_indices)
}

/// Ordered agent summaries for `ordered_pane_ids` alongside sanitized depth
/// levels when worker nesting is active.
pub(crate) fn ordered_agents_and_depths<'a>(
    snapshot: &'a ClientShellSnapshot,
    ordered_pane_ids: &[String],
    nest: bool,
) -> (Vec<&'a ClientShellAgent>, Vec<usize>) {
    let ordered_agents = ordered_pane_ids
        .iter()
        .filter_map(|id| snapshot.agents.iter().find(|agent| agent.pane_id == *id))
        .collect::<Vec<_>>();
    let raw_depths = if nest {
        let keyed = ordered_agents
            .iter()
            .map(|agent| {
                (
                    agent.workspace_id.as_str(),
                    agent.pane_id.as_str(),
                    agent.parent.as_deref(),
                )
            })
            .collect::<Vec<_>>();
        super::agent_nesting::depths_by_group(&keyed)
    } else {
        vec![0; ordered_agents.len()]
    };
    (ordered_agents, raw_depths)
}

/// Inclusive-exclusive bounds `(start, end)` of the depth-0 subtree containing
/// `pos` when `nest` is true, or `(pos, pos + 1)` when flat.
pub(crate) fn subtree_bounds(
    ordered_agents: &[&ClientShellAgent],
    raw_depths: &[usize],
    nest: bool,
    pos: usize,
) -> (usize, usize) {
    if !nest {
        return (pos, pos + 1);
    }
    let target_ws = ordered_agents[pos].workspace_id.as_str();
    let mut start = pos;
    while start > 0 && ordered_agents[start].workspace_id == target_ws && raw_depths[start] > 0 {
        start -= 1;
    }
    let mut end = pos + 1;
    while end < ordered_agents.len()
        && ordered_agents[end].workspace_id == target_ws
        && raw_depths[end] > 0
    {
        end += 1;
    }
    (start, end)
}

/// Resolve the normalized pin target for `pane_id` in `snapshot`: when nesting
/// is active, any nested worker maps to its enclosing depth-0 subtree root in
/// the same workspace; when flat, maps to `pane_id` itself. Returns `None` when
/// pinning is disabled, an agent view filter is active, or `pane_id` is not an
/// agent in `ordered_pane_ids`.
pub(crate) fn effective_pin_target(
    snapshot: &ClientShellSnapshot,
    view_label: Option<&str>,
    config: &super::ClientShellConfig,
    ordered_pane_ids: &[String],
    pane_id: &str,
) -> Option<String> {
    if !config.pinned_agents || view_label.is_some() {
        return None;
    }
    let nest = agent_panel_nests_workers(config, view_label);
    let (ordered_agents, raw_depths) = ordered_agents_and_depths(snapshot, ordered_pane_ids, nest);
    let pos = ordered_agents
        .iter()
        .position(|agent| agent.pane_id == pane_id)?;
    let (sub_start, _) = subtree_bounds(&ordered_agents, &raw_depths, nest, pos);
    Some(ordered_agents[sub_start].pane_id.clone())
}
