//! Pure worker-helper folding and collapsible `idle` group entry builder
//! shared by single-endpoint and multi-endpoint expanded agent panels.
//!
//! Connector invariant for urgent (`Blocked`/`Error`) peek-through:
//! - Raw tree depths are sanitized first by `agent_nesting::depths_by_group`
//!   (handling cycles, missing parents, out-of-order parents, and duplicate ids).
//! - Under a folded parent row `P`, every descendant with `Blocked` or `Error`
//!   remains visible inside `P`'s subtree at effective depth
//!   `nearest_visible_ancestor.eff_depth + 1`.
//! - All remaining hidden non-urgent descendants under folded `P` collapse
//!   into one summary row (`▸ +1 helper` / `▸ +N helpers`) at `P.eff_depth + 1`
//!   (omitted when `hidden_count == 0`).
//! - Passing the resulting visible effective depths to `agent_nesting::levels`
//!   guarantees coherent `│` / `├─` / `└─` tree connectors at arbitrary depth.

use super::agent_folds::{AgentFolds, agent_panel_grouped, agent_panel_nests_workers};
use super::agent_idle_folds::{
    emit_collapsible_section, emit_main_section, partition_idle_subtrees,
};
use super::agent_pins::partition_pinned_subtrees;
use super::snapshot::ClientEndpointId;
use super::status::AgentStatus;

/// Minimal ordered metadata needed to partition idle subtrees, fold worker
/// helpers, and compute coherent tree connectors.
#[derive(Debug, Clone)]
pub(crate) struct FoldInput<'a> {
    pub endpoint_id: ClientEndpointId,
    pub workspace_id: &'a str,
    /// The name the agent's space is listed under. Spaces of one name on one
    /// machine are one group.
    pub space_label: Option<&'a str>,
    pub pane_id: &'a str,
    pub parent: Option<&'a str>,
    pub status: AgentStatus,
    pub focused: bool,
}

/// Output entry sequence shared by `chrome::agent_rows` and
/// `chrome::endpoint_agents`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FoldedEntry {
    Space {
        endpoint_id: ClientEndpointId,
        /// The first space of the name.
        workspace_id: String,
        /// The space name the header folds.
        label: String,
        collapsed: bool,
        /// Agents in the group.
        count: usize,
        contains_focused: bool,
    },
    Agent {
        input_index: usize,
        levels: Vec<bool>,
        /// `Some(true)` on an expanded parent (`▾`), `Some(false)` on a folded
        /// parent whose helpers are all `Blocked` (`▸`, zero hidden helpers).
        parent_toggle: Option<bool>,
        /// `true` when this folded parent hides the focused agent inside its
        /// collapsed helpers.
        hides_focused: bool,
    },
    HelperSummary {
        endpoint_id: ClientEndpointId,
        parent_pane_id: String,
        hidden_count: usize,
        levels: Vec<bool>,
    },
    PinnedHeader {
        count: usize,
        expanded: bool,
        contains_focused: bool,
    },
    IdleHeader {
        count: usize,
        expanded: bool,
        contains_focused: bool,
    },
}

/// Partition into top `pinned` group, main section, and trailing `idle` group,
/// emit space headers without orphaned empties, apply helper folding with
/// `Blocked` peek-through, and compute tree connectors. Agents of a single
/// space get no space header: it would repeat what every row says.
pub(crate) fn fold_panel_entries(
    items: &[FoldInput<'_>],
    view_label: Option<&str>,
    config: &super::ClientShellConfig,
    folds: &AgentFolds<'_>,
) -> Vec<FoldedEntry> {
    if items.is_empty() {
        return Vec::new();
    }
    let grouped = agent_panel_grouped(config, view_label);
    let nest = agent_panel_nests_workers(config, view_label);
    let fold_helpers = config.fold_worker_helpers && nest;
    let show_pinned = config.pinned_agents && view_label.is_none();
    let fold_idle = config.fold_idle_agents && view_label.is_none();

    let raw_depths = compute_raw_depths(items, nest);
    let (pinned_indices, unpinned_indices) = if show_pinned {
        partition_pinned_subtrees(items, &raw_depths, nest, folds)
    } else {
        (Vec::new(), (0..items.len()).collect())
    };
    let (main_indices, idle_indices) = if fold_idle {
        partition_idle_subtrees(items, &unpinned_indices, &raw_depths, nest)
    } else {
        (unpinned_indices, Vec::new())
    };

    let mut entries = Vec::new();
    let pinned_expanded = folds.pinned_expanded;
    emit_collapsible_section(
        items,
        &pinned_indices,
        &raw_depths,
        nest,
        fold_helpers,
        folds,
        pinned_expanded,
        |count, contains_focused| FoldedEntry::PinnedHeader {
            count,
            expanded: pinned_expanded,
            contains_focused,
        },
        &mut entries,
    );
    // Below the `pinned` group even a single space says where it starts.
    let headed = grouped && (!entries.is_empty() || spans_two_spaces(items));
    emit_main_section(
        items,
        &main_indices,
        &raw_depths,
        headed,
        nest,
        fold_helpers,
        folds,
        &mut entries,
    );
    let idle_expanded = folds.idle_expanded;
    emit_collapsible_section(
        items,
        &idle_indices,
        &raw_depths,
        nest,
        fold_helpers,
        folds,
        idle_expanded,
        |count, contains_focused| FoldedEntry::IdleHeader {
            count,
            expanded: idle_expanded,
            contains_focused,
        },
        &mut entries,
    );

    entries
}

/// The group an item belongs to when the panel is grouped by space.
pub(super) fn space_key<'a>(item: &'a FoldInput<'_>) -> (&'a ClientEndpointId, &'a str) {
    (
        &item.endpoint_id,
        item.space_label.unwrap_or(item.workspace_id),
    )
}

fn spans_two_spaces(items: &[FoldInput<'_>]) -> bool {
    items
        .windows(2)
        .any(|pair| space_key(&pair[0]) != space_key(&pair[1]))
}

fn compute_raw_depths(items: &[FoldInput<'_>], nest: bool) -> Vec<usize> {
    if !nest {
        return vec![0; items.len()];
    }
    let keyed = items
        .iter()
        .map(|item| {
            (
                (&item.endpoint_id, item.workspace_id),
                item.pane_id,
                item.parent,
            )
        })
        .collect::<Vec<_>>();
    super::agent_nesting::depths_by_group(&keyed)
}

enum RawSlot {
    Agent {
        input_index: usize,
        parent_toggle: Option<bool>,
        hides_focused: bool,
    },
    HelperSummary {
        endpoint_id: ClientEndpointId,
        parent_pane_id: String,
        hidden_count: usize,
    },
}

pub(super) fn emit_group(
    items: &[FoldInput<'_>],
    run: &[usize],
    raw_depths: &[usize],
    nest: bool,
    fold_helpers: bool,
    folds: &AgentFolds<'_>,
    out: &mut Vec<FoldedEntry>,
) {
    if !nest {
        for &input_index in run {
            out.push(FoldedEntry::Agent {
                input_index,
                levels: Vec::new(),
                parent_toggle: None,
                hides_focused: false,
            });
        }
        return;
    }

    let mut slots: Vec<(RawSlot, usize)> = Vec::with_capacity(run.len());
    let mut cursor = 0;
    while cursor < run.len() {
        let subtree_end = subtree_boundary(run, raw_depths, cursor);
        emit_subtree(
            items,
            run,
            raw_depths,
            cursor,
            0,
            subtree_end,
            fold_helpers,
            folds,
            &mut slots,
        );
        cursor = subtree_end;
    }

    let depths = slots.iter().map(|(_, depth)| *depth).collect::<Vec<_>>();
    let levels = super::agent_nesting::levels(&depths);
    for ((slot, _), row_levels) in slots.into_iter().zip(levels) {
        match slot {
            RawSlot::Agent {
                input_index,
                parent_toggle,
                hides_focused,
            } => out.push(FoldedEntry::Agent {
                input_index,
                levels: row_levels,
                parent_toggle,
                hides_focused,
            }),
            RawSlot::HelperSummary {
                endpoint_id,
                parent_pane_id,
                hidden_count,
            } => out.push(FoldedEntry::HelperSummary {
                endpoint_id,
                parent_pane_id,
                hidden_count,
                levels: row_levels,
            }),
        }
    }
}

fn subtree_boundary(run: &[usize], raw_depths: &[usize], root_pos: usize) -> usize {
    let root_depth = raw_depths[run[root_pos]];
    let mut end = root_pos + 1;
    while end < run.len() && raw_depths[run[end]] > root_depth {
        end += 1;
    }
    end
}

#[allow(clippy::too_many_arguments)]
fn emit_subtree(
    items: &[FoldInput<'_>],
    run: &[usize],
    raw_depths: &[usize],
    pos: usize,
    eff_depth: usize,
    subtree_end: usize,
    fold_helpers: bool,
    folds: &AgentFolds<'_>,
    out: &mut Vec<(RawSlot, usize)>,
) {
    let input_index = run[pos];
    let has_children = pos + 1 < subtree_end;
    if !fold_helpers || !has_children {
        out.push((
            RawSlot::Agent {
                input_index,
                parent_toggle: None,
                hides_focused: false,
            },
            eff_depth,
        ));
        let mut cursor = pos + 1;
        while cursor < subtree_end {
            let child_end = subtree_boundary(run, raw_depths, cursor).min(subtree_end);
            emit_subtree(
                items,
                run,
                raw_depths,
                cursor,
                eff_depth + 1,
                child_end,
                fold_helpers,
                folds,
                out,
            );
            cursor = child_end;
        }
        return;
    }

    let parent = &items[input_index];
    if folds.is_helper_expanded(&parent.endpoint_id, parent.pane_id) {
        out.push((
            RawSlot::Agent {
                input_index,
                parent_toggle: Some(true),
                hides_focused: false,
            },
            eff_depth,
        ));
        let mut cursor = pos + 1;
        while cursor < subtree_end {
            let child_end = subtree_boundary(run, raw_depths, cursor).min(subtree_end);
            emit_subtree(
                items,
                run,
                raw_depths,
                cursor,
                eff_depth + 1,
                child_end,
                fold_helpers,
                folds,
                out,
            );
            cursor = child_end;
        }
        return;
    }

    // Folded parent: keep every attention-needing (`Blocked` or `Error`)
    // descendant visible under its nearest visible ancestor and collapse
    // remaining hidden descendants into one summary row at `eff_depth + 1`.
    let mut vis_stack = vec![(raw_depths[input_index], eff_depth)];
    let mut peek_slots = Vec::new();
    let mut hidden_count = 0usize;
    let mut hides_focused = false;
    for &desc_index in &run[pos + 1..subtree_end] {
        let desc_depth = raw_depths[desc_index];
        while vis_stack.len() > 1 && vis_stack.last().is_some_and(|(rd, _)| *rd >= desc_depth) {
            vis_stack.pop();
        }
        let desc = &items[desc_index];
        if desc.status.needs_attention() {
            let child_eff = vis_stack.last().map_or(eff_depth + 1, |(_, d)| *d + 1);
            vis_stack.push((desc_depth, child_eff));
            peek_slots.push((
                RawSlot::Agent {
                    input_index: desc_index,
                    parent_toggle: None,
                    hides_focused: false,
                },
                child_eff,
            ));
        } else {
            hidden_count += 1;
            if desc.focused {
                hides_focused = true;
            }
        }
    }

    out.push((
        RawSlot::Agent {
            input_index,
            parent_toggle: (hidden_count == 0).then_some(false),
            hides_focused,
        },
        eff_depth,
    ));
    out.extend(peek_slots);
    if hidden_count > 0 {
        out.push((
            RawSlot::HelperSummary {
                endpoint_id: parent.endpoint_id.clone(),
                parent_pane_id: parent.pane_id.to_owned(),
                hidden_count,
            },
            eff_depth + 1,
        ));
    }
}

#[cfg(test)]
#[path = "agent_helper_folds_tests.rs"]
mod tests;
