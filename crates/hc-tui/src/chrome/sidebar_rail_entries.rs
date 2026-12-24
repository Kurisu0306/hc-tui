use crate::config::SpaceIdentityMarkStyle;

use super::agent_rows::{AgentRow, PanelRow, panel_rows_with_folds};
use super::endpoint_agents::{PanelEntry, panel_entries};
use super::render::ShellRenderState;
use super::sidebar_compact::{compact_endpoint_agent_counts, compact_snapshot_agent_counts};
use super::sidebar_compact_agent_row::snapshot_agent_meta;
use super::snapshot::{ClientEndpointId, ClientEndpointStatus, ClientShellSnapshot};

/// Effective mark style for rail rows: `"color"` stays `Color`, `"none"` / `"letter"` resolve to `Letter`.
pub(super) fn rail_mark_style(configured: SpaceIdentityMarkStyle) -> SpaceIdentityMarkStyle {
    match configured {
        SpaceIdentityMarkStyle::Color => SpaceIdentityMarkStyle::Color,
        SpaceIdentityMarkStyle::None | SpaceIdentityMarkStyle::Letter => {
            SpaceIdentityMarkStyle::Letter
        }
    }
}

/// Format blocked agent count for the rail agents header badge.
pub(super) fn format_rail_blocked_badge(blocked: usize) -> Option<String> {
    match blocked {
        0 => None,
        1..=9 => Some(format!(" {blocked}!")),
        10..=99 => Some(format!("{blocked}!")),
        _ => Some("99+!".to_owned()),
    }
}

/// Format count for the rail pinned or idle section header (`N` / `9+`).
pub(super) fn format_rail_pinned_count(count: usize) -> String {
    if count <= 9 {
        count.to_string()
    } else {
        "9+".to_owned()
    }
}

/// Format folded helper summary row text (`▸+N` / `+99+`).
pub(super) fn format_rail_helper_summary(hidden_count: usize) -> String {
    if hidden_count <= 99 {
        format!("▸+{hidden_count}")
    } else {
        "+99+".to_owned()
    }
}

pub(super) fn active_snapshot<'a>(
    state: &'a ShellRenderState<'a>,
) -> Option<&'a ClientShellSnapshot> {
    state
        .endpoints
        .iter()
        .find(|endpoint| &endpoint.endpoint_id == state.active_endpoint_id)
        .and_then(|endpoint| endpoint.snapshot.as_deref())
}

pub(super) enum RailAgentItem {
    CollapsedSpace {
        endpoint_id: ClientEndpointId,
        workspace_id: String,
        workspace_label: String,
        contains_focused: bool,
        stale: bool,
    },
    Agent {
        endpoint_id: ClientEndpointId,
        row: AgentRow,
        workspace_id: String,
        workspace_label: String,
        is_nested_helper: bool,
        stale: bool,
    },
    HelperSummary {
        endpoint_id: ClientEndpointId,
        parent_pane_id: String,
        hidden_count: usize,
        stale: bool,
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

impl RailAgentItem {
    pub(super) fn is_pane(&self, pane_id: &str) -> bool {
        matches!(self, Self::Agent { row, .. } if row.pane_id == pane_id)
    }

    pub(super) fn is_focused_agent(&self) -> bool {
        matches!(self, Self::Agent { row, .. } if row.focused)
    }

    pub(super) fn is_open_header(&self) -> bool {
        matches!(
            self,
            Self::PinnedHeader { expanded: true, .. } | Self::IdleHeader { expanded: true, .. }
        )
    }

    pub(super) fn encloses_focused(&self) -> bool {
        match self {
            Self::CollapsedSpace {
                contains_focused, ..
            }
            | Self::PinnedHeader {
                contains_focused, ..
            }
            | Self::IdleHeader {
                contains_focused, ..
            } => *contains_focused,
            Self::Agent { row, .. } => row.hides_focused,
            Self::HelperSummary { .. } => false,
        }
    }
}

fn lookup_workspace_label(snapshot: Option<&ClientShellSnapshot>, workspace_id: &str) -> String {
    snapshot
        .and_then(|snap| {
            snap.workspaces
                .iter()
                .find(|workspace| workspace.workspace_id == workspace_id)
        })
        .map(|workspace| workspace.label.clone())
        .unwrap_or_default()
}

fn agent_item_from_row(
    snapshot: Option<&ClientShellSnapshot>,
    endpoint_id: ClientEndpointId,
    row: AgentRow,
    fallback_workspace_id: Option<&str>,
    stale: bool,
) -> RailAgentItem {
    let (workspace_id, workspace_label, is_nested_helper) = snapshot
        .and_then(|snap| snapshot_agent_meta(snap, &row.pane_id))
        .map(|meta| {
            (
                meta.workspace_id.to_owned(),
                meta.workspace_label.to_owned(),
                meta.worker_name.is_some() && !row.levels.is_empty(),
            )
        })
        .unwrap_or_else(|| {
            let ws_id = fallback_workspace_id.unwrap_or_default().to_owned();
            let ws_label = lookup_workspace_label(snapshot, &ws_id);
            (ws_id, ws_label, false)
        });
    RailAgentItem::Agent {
        endpoint_id,
        row,
        workspace_id,
        workspace_label,
        is_nested_helper,
        stale,
    }
}

pub(super) fn collect_rail_agent_items(
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    state: &ShellRenderState<'_>,
) -> (usize, Vec<RailAgentItem>) {
    if state.endpoints.len() <= 1 {
        let (_, blocked) = compact_snapshot_agent_counts(snapshot);
        let items = panel_rows_with_folds(snapshot, config, &state.agent_folds)
            .into_iter()
            .filter_map(|row| match row {
                PanelRow::Space {
                    workspace_id,
                    collapsed,
                    contains_focused,
                    ..
                } => collapsed.then(|| RailAgentItem::CollapsedSpace {
                    endpoint_id: ClientEndpointId::Local,
                    workspace_label: lookup_workspace_label(Some(snapshot), &workspace_id),
                    workspace_id,
                    contains_focused,
                    stale: false,
                }),
                PanelRow::Agent(row) => Some(agent_item_from_row(
                    Some(snapshot),
                    ClientEndpointId::Local,
                    row,
                    None,
                    false,
                )),
                PanelRow::HelperSummary {
                    endpoint_id,
                    parent_pane_id,
                    hidden_count,
                    ..
                } => Some(RailAgentItem::HelperSummary {
                    endpoint_id,
                    parent_pane_id,
                    hidden_count,
                    stale: false,
                }),
                PanelRow::PinnedHeader {
                    count,
                    expanded,
                    contains_focused,
                    ..
                } => Some(RailAgentItem::PinnedHeader {
                    count,
                    expanded,
                    contains_focused,
                }),
                PanelRow::IdleHeader {
                    count,
                    expanded,
                    contains_focused,
                    ..
                } => Some(RailAgentItem::IdleHeader {
                    count,
                    expanded,
                    contains_focused,
                }),
            })
            .collect();
        return (blocked, items);
    }

    let (_, blocked) = compact_endpoint_agent_counts(state.endpoints);
    let view_label = active_snapshot(state).and_then(|snap| snap.agent_view_label.as_deref());
    let items = panel_entries(
        state.endpoints,
        state.active_endpoint_id,
        view_label,
        config,
        state.agent_folds,
    )
    .into_iter()
    .filter_map(|entry| match entry {
        PanelEntry::Space {
            endpoint_id,
            workspace_id,
            collapsed,
            contains_focused,
            ..
        } => collapsed.then(|| {
            let endpoint = state
                .endpoints
                .iter()
                .find(|ep| ep.endpoint_id == endpoint_id);
            let stale = endpoint.is_some_and(|ep| ep.status != ClientEndpointStatus::Online);
            let workspace_label = lookup_workspace_label(
                endpoint.and_then(|ep| ep.snapshot.as_deref()),
                &workspace_id,
            );
            RailAgentItem::CollapsedSpace {
                endpoint_id,
                workspace_id,
                workspace_label,
                contains_focused,
                stale,
            }
        }),
        PanelEntry::Agent(ep_row) => {
            let ep_snap = state
                .endpoints
                .iter()
                .find(|ep| ep.endpoint_id == ep_row.endpoint_id)
                .and_then(|ep| ep.snapshot.as_deref());
            Some(agent_item_from_row(
                ep_snap,
                ep_row.endpoint_id,
                ep_row.agent,
                Some(&ep_row.workspace_id),
                ep_row.stale,
            ))
        }
        PanelEntry::HelperSummary {
            endpoint_id,
            parent_pane_id,
            hidden_count,
            stale,
            ..
        } => Some(RailAgentItem::HelperSummary {
            endpoint_id,
            parent_pane_id,
            hidden_count,
            stale,
        }),
        PanelEntry::PinnedHeader {
            count,
            expanded,
            contains_focused,
            ..
        } => Some(RailAgentItem::PinnedHeader {
            count,
            expanded,
            contains_focused,
        }),
        PanelEntry::IdleHeader {
            count,
            expanded,
            contains_focused,
            ..
        } => Some(RailAgentItem::IdleHeader {
            count,
            expanded,
            contains_focused,
        }),
    })
    .collect();
    (blocked, items)
}
