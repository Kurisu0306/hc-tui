//! Subtree-aware `idle` group partitioning and section emission for the
//! sidebar agents panel.

use super::agent_folds::AgentFolds;
use super::agent_helper_folds::{FoldInput, FoldedEntry, emit_group, space_key};
use super::status::AgentStatus;

/// Split ordered panel indices into main-section indices and trailing `idle`
/// group indices, preserving depth-0 subtree boundaries when `nest` is true.
pub(super) fn partition_idle_subtrees(
    items: &[FoldInput<'_>],
    indices: &[usize],
    raw_depths: &[usize],
    nest: bool,
) -> (Vec<usize>, Vec<usize>) {
    let mut main_indices = Vec::new();
    let mut idle_indices = Vec::new();
    let mut cursor = 0;
    while cursor < indices.len() {
        let start = cursor;
        let first = &items[indices[start]];
        let ep = &first.endpoint_id;
        let ws = first.workspace_id;
        cursor += 1;
        if nest {
            while cursor < indices.len() {
                let candidate = &items[indices[cursor]];
                if candidate.endpoint_id != *ep
                    || candidate.workspace_id != ws
                    || raw_depths[indices[cursor]] == 0
                {
                    break;
                }
                cursor += 1;
            }
        }
        if indices[start..cursor]
            .iter()
            .all(|&idx| items[idx].status == AgentStatus::Idle)
        {
            idle_indices.extend_from_slice(&indices[start..cursor]);
        } else {
            main_indices.extend_from_slice(&indices[start..cursor]);
        }
    }
    (main_indices, idle_indices)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_main_section(
    items: &[FoldInput<'_>],
    indices: &[usize],
    raw_depths: &[usize],
    headed: bool,
    nest: bool,
    fold_helpers: bool,
    folds: &AgentFolds<'_>,
    out: &mut Vec<FoldedEntry>,
) {
    if !headed {
        emit_runs(items, indices, raw_depths, nest, fold_helpers, folds, out);
        return;
    }
    for run in indices.chunk_by(|a, b| space_key(&items[*a]) == space_key(&items[*b])) {
        let (endpoint_id, label) = space_key(&items[run[0]]);
        let collapsed = folds.is_folded(endpoint_id, label);
        out.push(FoldedEntry::Space {
            endpoint_id: endpoint_id.clone(),
            workspace_id: items[run[0]].workspace_id.to_owned(),
            label: label.to_owned(),
            collapsed,
            count: run.len(),
            contains_focused: collapsed && run.iter().any(|&idx| items[idx].focused),
        });
        if !collapsed {
            emit_runs(items, run, raw_depths, nest, fold_helpers, folds, out);
        }
    }
}

pub(super) fn emit_runs(
    items: &[FoldInput<'_>],
    indices: &[usize],
    raw_depths: &[usize],
    nest: bool,
    fold_helpers: bool,
    folds: &AgentFolds<'_>,
    out: &mut Vec<FoldedEntry>,
) {
    let mut cursor = 0;
    while cursor < indices.len() {
        let run_end = next_group_end(items, indices, cursor);
        emit_group(
            items,
            &indices[cursor..run_end],
            raw_depths,
            nest,
            fold_helpers,
            folds,
            out,
        );
        cursor = run_end;
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_collapsible_section(
    items: &[FoldInput<'_>],
    indices: &[usize],
    raw_depths: &[usize],
    nest: bool,
    fold_helpers: bool,
    folds: &AgentFolds<'_>,
    expanded: bool,
    make_header: impl FnOnce(usize, bool) -> FoldedEntry,
    out: &mut Vec<FoldedEntry>,
) {
    if indices.is_empty() {
        return;
    }
    let contains_focused = !expanded && indices.iter().any(|&idx| items[idx].focused);
    out.push(make_header(indices.len(), contains_focused));
    if expanded {
        emit_runs(items, indices, raw_depths, nest, fold_helpers, folds, out);
    }
}

fn next_group_end(items: &[FoldInput<'_>], indices: &[usize], start: usize) -> usize {
    let ep = &items[indices[start]].endpoint_id;
    let ws = items[indices[start]].workspace_id;
    let mut end = start + 1;
    while end < indices.len() {
        let candidate = &items[indices[end]];
        if candidate.endpoint_id != *ep || candidate.workspace_id != ws {
            break;
        }
        end += 1;
    }
    end
}
