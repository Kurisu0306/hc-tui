//! The order one machine's agents are listed in: the panel's sort, spaces of
//! one name kept together, narrowed to the chip filter's space and without
//! the agents of folded spaces.

use std::collections::HashSet;

use super::agent_urgency::urgency_by_pane;
use super::snapshot::{ClientShellAgent, ClientShellSnapshot, ClientShellWorkspace};

/// How one machine's agents are listed.
#[derive(Clone, Copy)]
pub(crate) struct AgentListOrder<'a> {
    pub sort: crate::config::AgentPanelSortConfig,
    /// Space name the list is narrowed to.
    pub space: Option<&'a str>,
    /// Space names whose agents are folded away. `None` keeps every agent, as a list that
    /// draws the folded spaces' headers itself needs.
    pub collapsed: Option<&'a HashSet<String>>,
    /// Tree sidebar: spaces in spaces-list order, each one's agents by urgency.
    pub tree: bool,
}

/// The agents of `snapshot` in panel order, with nothing folded or filtered.
pub(crate) fn ordered_agent_pane_ids(
    snapshot: &ClientShellSnapshot,
    sort: crate::config::AgentPanelSortConfig,
) -> Vec<String> {
    ordered_agent_pane_ids_in(
        snapshot,
        AgentListOrder {
            sort,
            space: None,
            collapsed: None,
            tree: false,
        },
    )
}

pub(crate) fn ordered_agent_pane_ids_in(
    snapshot: &ClientShellSnapshot,
    order: AgentListOrder<'_>,
) -> Vec<String> {
    // Only orders that compare space names need them.
    let gathers = order.sort == crate::config::AgentPanelSortConfig::Spaces
        && snapshot.agent_view_label.is_none()
        && snapshot.agents.len() > 1;
    let spaces = if order.space.is_some() || order.tree || gathers {
        super::agent_filter::space_labels(snapshot)
    } else {
        Vec::new()
    };
    ordered_agent_pane_ids_among(snapshot, &spaces, order)
}

/// `ordered_agent_pane_ids_in` for a caller that already holds the snapshot's `spaces`.
pub(crate) fn ordered_agent_pane_ids_among(
    snapshot: &ClientShellSnapshot,
    spaces: &[(&ClientShellWorkspace, &str)],
    order: AgentListOrder<'_>,
) -> Vec<String> {
    let name = |agent: &ClientShellAgent| {
        super::agent_filter::space_name(spaces, &agent.workspace_id).to_owned()
    };
    let kept = |agent: &&ClientShellAgent| {
        order.space.is_none_or(|space| {
            super::agent_filter::space_name(spaces, &agent.workspace_id) == space
        })
    };
    let asleep =
        |agent: &ClientShellAgent| agent.agent_status == super::status::AgentStatus::Hibernated;
    let viewed = snapshot.agent_view_label.is_some();
    let mut agents = if viewed {
        snapshot
            .agent_order
            .iter()
            .filter_map(|pane_id| {
                snapshot
                    .agents
                    .iter()
                    .find(|agent| agent.pane_id == pane_id.as_str())
            })
            .filter(kept)
            .collect::<Vec<_>>()
    } else {
        snapshot.agents.iter().filter(kept).collect::<Vec<_>>()
    };
    let folded = |agents: &mut Vec<&ClientShellAgent>| {
        if let Some(collapsed) = order.collapsed.filter(|collapsed| !collapsed.is_empty()) {
            agents.retain(|agent| !collapsed.contains(&name(agent)));
        }
    };
    if order.tree {
        folded(&mut agents);
        let urgency = urgency_by_pane(&snapshot.agents);
        let rank = |agent: &ClientShellAgent| {
            let space = super::agent_filter::space_name(spaces, &agent.workspace_id);
            spaces
                .iter()
                .position(|(_, name)| *name == space)
                .unwrap_or(usize::MAX)
        };
        agents.sort_by_key(|agent| {
            (
                rank(agent),
                asleep(agent),
                std::cmp::Reverse(urgency.of(&agent.pane_id)),
            )
        });
    } else if !viewed {
        match order.sort {
            crate::config::AgentPanelSortConfig::Priority => {
                let urgency = urgency_by_pane(&snapshot.agents);
                agents.sort_by_key(|agent| {
                    (
                        asleep(agent),
                        std::cmp::Reverse(urgency.of(&agent.pane_id)),
                        std::cmp::Reverse(agent.state_change_seq),
                    )
                });
            }
            crate::config::AgentPanelSortConfig::Spaces if order.space.is_none() => {
                let ranks = super::agent_groups::first_appearance_ranks(
                    agents.iter().map(|agent| name(agent)),
                );
                if agents.iter().any(|agent| asleep(agent)) {
                    // Hibernated agents sit after the running ones of
                    // their own space; the spaces keep their order.
                    let mut ranked = std::mem::take(&mut agents)
                        .into_iter()
                        .zip(ranks)
                        .collect::<Vec<_>>();
                    ranked.sort_by_key(|(agent, rank)| (*rank, asleep(agent)));
                    agents = ranked.into_iter().map(|(agent, _)| agent).collect();
                } else {
                    super::agent_groups::gather_by_rank(&mut agents, ranks);
                }
                // One space draws no header, so nothing there could be unfolded again.
                if !super::agent_groups::group_starts(agents.iter().map(|agent| name(agent)))
                    .is_empty()
                {
                    folded(&mut agents);
                }
            }
            crate::config::AgentPanelSortConfig::Spaces => {}
        }
    }
    agents
        .into_iter()
        .map(|agent| agent.pane_id.clone())
        .collect()
}
