//! How urgent an agents panel row is, for the priority order: its own status,
//! or the most urgent status of the hidden workers under it, whichever ranks
//! higher, so a parent whose helper is blocked sorts with the blocked rows.
use std::collections::{HashMap, HashSet};

use super::snapshot::ClientShellAgent;
use super::status::status_priority;

/// The urgency of each agent of a snapshot, by pane id.
pub(crate) struct Urgency<'a>(HashMap<&'a str, u8>);

impl Urgency<'_> {
    /// The urgency of `pane_id`; 0 for an id the snapshot does not list.
    pub(crate) fn of(&self, pane_id: &str) -> u8 {
        self.0.get(pane_id).copied().unwrap_or_default()
    }
}

/// The urgency of each of `agents` by pane id: the highest `status_priority`
/// among the agent itself and all its hidden descendants, at any depth.
///
/// A descendant raises every ancestor on its chain of parents that has a row
/// of its own; the walk stops at a parent with no row, and at an id it has
/// already visited, so a parent cycle or a repeated id never loops. With no
/// hidden workers this is each agent's own priority.
pub(crate) fn urgency_by_pane(agents: &[ClientShellAgent]) -> Urgency<'_> {
    let mut urgency = HashMap::<&str, u8>::new();
    let mut parent_of = HashMap::<&str, &str>::new();
    for agent in agents {
        let own = status_priority(agent.agent_status);
        urgency
            .entry(agent.pane_id.as_str())
            .and_modify(|rank| *rank = (*rank).max(own))
            .or_insert(own);
        if let Some(parent) = agent.parent.as_deref() {
            parent_of.entry(agent.pane_id.as_str()).or_insert(parent);
        }
    }
    for agent in agents {
        let own = status_priority(agent.agent_status);
        let mut visited = HashSet::from([agent.pane_id.as_str()]);
        let mut next = parent_of.get(agent.pane_id.as_str()).copied();
        while let Some(parent) = next.filter(|parent| visited.insert(parent)) {
            let Some(rank) = urgency.get_mut(parent) else {
                break;
            };
            *rank = (*rank).max(own);
            next = parent_of.get(parent).copied();
        }
    }
    Urgency(urgency)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::status::AgentStatus;

    fn agent(id: &str, parent: Option<&str>, status: AgentStatus) -> ClientShellAgent {
        ClientShellAgent {
            pane_id: id.into(),
            workspace_id: "w".into(),
            tab_id: "t".into(),
            name: None,
            parent: parent.map(str::to_owned),
            display_agent: None,
            agent: None,
            title: None,
            terminal_title: None,
            terminal_title_stripped: None,
            status_msg: None,
            agent_status: status,
            reason: None,
            status_ms: None,
            state_change_seq: 0,
            state_labels: Vec::new(),
            tokens: Vec::new(),
            focused: false,
            worker_popup: parent.is_some(),
        }
    }

    #[test]
    fn an_ancestor_takes_the_most_urgent_status_of_its_subtree_at_any_depth() {
        use AgentStatus::*;
        let agents = [
            agent("a", None, Idle),
            agent("b", Some("a"), Working),
            agent("c", Some("b"), Blocked),
            agent("d", Some("a"), Done),
            agent("e", None, Working),
        ];
        let urgency = urgency_by_pane(&agents);
        assert_eq!(
            ["a", "b", "c", "d", "e"].map(|id| urgency.of(id)),
            [6, 6, 6, 4, 3]
        );
        let with_error = [
            agent("a", None, Idle),
            agent("b", Some("a"), Error),
            agent("c", None, Done),
        ];
        let urgency = urgency_by_pane(&with_error);
        assert_eq!(["a", "b", "c"].map(|id| urgency.of(id)), [5, 5, 4]);
    }

    #[test]
    fn with_no_workers_every_row_ranks_by_its_own_status() {
        use AgentStatus::*;
        let agents = [agent("a", None, Idle), agent("b", None, Done)];
        let urgency = urgency_by_pane(&agents);
        assert_eq!(["a", "b"].map(|id| urgency.of(id)), [1, 4]);
    }

    #[test]
    fn a_parent_cycle_a_repeated_id_or_a_parent_without_a_row_never_loops() {
        use AgentStatus::*;
        let cycle = [
            agent("a", Some("b"), Idle),
            agent("b", Some("a"), Blocked),
            agent("c", Some("c"), Working),
            agent("c", Some("gone"), Done),
        ];
        let urgency = urgency_by_pane(&cycle);
        assert_eq!(["a", "b", "c"].map(|id| urgency.of(id)), [6, 6, 4]);
        assert_eq!(urgency.of("gone"), 0);
    }
}
