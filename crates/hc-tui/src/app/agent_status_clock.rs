//! Elapsed-age tracking for compact agent rows.
//!
//! Hydrates initial attach, reconnect, and updated root `status_ms` timestamps
//! with bounded skew clamping (`<= 60 s`), falls back to client-observed
//! monotonic `Instant` stamps when `status_ms` is absent or unchanged across a
//! transition, preserves stored stamps across unchanged metadata or NTP clock
//! shifts, and resets cleanly on core reconnect.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hc_proto::watch::View;

use crate::app::App;
use crate::chrome::snapshot::{ClientEndpointId, ClientShellEndpoint};
use crate::chrome::status::AgentStatus;

#[cfg(test)]
#[path = "agent_status_clock_tests.rs"]
mod agent_status_clock_tests;

const MAX_FUTURE_SKEW_MS: u64 = 60_000;

/// Key into `AgentStatusClock`: `(endpoint_id, pane_id)`.
pub(crate) type AgentClockKey = (ClientEndpointId, String);

#[derive(Clone, Copy)]
struct ClockEntry {
    status: AgentStatus,
    since: Option<Instant>,
    last_status_ms: Option<u64>,
}

fn hydrate_instant(now: Instant, system_now_ms: u64, status_ms: Option<u64>) -> Option<Instant> {
    let ms = status_ms?;
    if ms > system_now_ms {
        return (ms - system_now_ms <= MAX_FUTURE_SKEW_MS).then_some(now);
    }
    now.checked_sub(Duration::from_millis(system_now_ms - ms))
}

fn mirror_since(
    since_by_pane: &mut HashMap<AgentClockKey, Instant>,
    key: AgentClockKey,
    since: Option<Instant>,
) {
    match since {
        Some(t) => {
            since_by_pane.insert(key, t);
        }
        None => {
            since_by_pane.remove(&key);
        }
    }
}

/// Status-transition and hydrated `status_ms` tracker stored on `ShellState`.
#[derive(Default)]
pub(crate) struct AgentStatusClock {
    core_id: Option<String>,
    entries: HashMap<AgentClockKey, ClockEntry>,
    since_by_pane: HashMap<AgentClockKey, Instant>,
}

impl AgentStatusClock {
    /// Sync tracked statuses against `endpoints` at monotonic `now`.
    pub(crate) fn sync(&mut self, view: &View, endpoints: &[ClientShellEndpoint], now: Instant) {
        let system_now_ms = u64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
        )
        .unwrap_or(u64::MAX);
        self.sync_at(view, endpoints, now, system_now_ms);
    }

    /// Sync tracked statuses against `endpoints` at monotonic `now` and wall-clock `system_now_ms`.
    pub(crate) fn sync_at(
        &mut self,
        view: &View,
        endpoints: &[ClientShellEndpoint],
        now: Instant,
        system_now_ms: u64,
    ) {
        if view.generation == 0 && view.inventory.seq() == 0 {
            return;
        }
        let next_core = view.core.as_ref().map(|core| core.id.clone());
        if self.core_id != next_core {
            self.core_id = next_core;
            self.entries.clear();
            self.since_by_pane.clear();
        }

        let mut present = HashSet::new();
        for endpoint in endpoints {
            let Some(snapshot) = endpoint.snapshot.as_deref() else {
                continue;
            };
            for agent in &snapshot.agents {
                let key = (endpoint.endpoint_id.clone(), agent.pane_id.clone());
                present.insert(key.clone());
                match self.entries.get_mut(&key) {
                    Some(entry) => {
                        if entry.status != agent.agent_status {
                            let since = if agent.agent_status == AgentStatus::Unknown {
                                None
                            } else if agent.status_ms.is_some()
                                && agent.status_ms != entry.last_status_ms
                            {
                                hydrate_instant(now, system_now_ms, agent.status_ms).or(Some(now))
                            } else {
                                Some(now)
                            };
                            entry.status = agent.agent_status;
                            entry.since = since;
                            entry.last_status_ms = agent.status_ms;
                            mirror_since(&mut self.since_by_pane, key, since);
                        } else {
                            if agent.agent_status != AgentStatus::Unknown
                                && agent.status_ms.is_some()
                                && agent.status_ms != entry.last_status_ms
                            {
                                let since = hydrate_instant(now, system_now_ms, agent.status_ms);
                                entry.since = since;
                                mirror_since(&mut self.since_by_pane, key, since);
                            }
                            entry.last_status_ms = agent.status_ms;
                        }
                    }
                    None => {
                        let since = if agent.agent_status == AgentStatus::Unknown {
                            None
                        } else {
                            hydrate_instant(now, system_now_ms, agent.status_ms)
                        };
                        self.entries.insert(
                            key.clone(),
                            ClockEntry {
                                status: agent.agent_status,
                                since,
                                last_status_ms: agent.status_ms,
                            },
                        );
                        mirror_since(&mut self.since_by_pane, key, since);
                    }
                }
            }
        }
        self.entries.retain(|key, _| present.contains(key));
        self.since_by_pane.retain(|key, _| present.contains(key));
    }

    /// Borrow the map of agents with an observed transition instant.
    pub(crate) fn since_map(&self) -> &HashMap<AgentClockKey, Instant> {
        &self.since_by_pane
    }

    /// Build a render context borrowing only the clock and current instant.
    pub(crate) fn compact_context(
        &self,
        compact_sidebar: bool,
        now: Instant,
    ) -> crate::chrome::sidebar_compact::CompactRenderContext<'_> {
        if !compact_sidebar {
            return crate::chrome::sidebar_compact::CompactRenderContext::empty();
        }
        crate::chrome::sidebar_compact::CompactRenderContext {
            status_since: Some(self.since_map()),
            now: Some(now),
        }
    }

    #[cfg(test)]
    pub(crate) fn status_since(
        &self,
        endpoint_id: &ClientEndpointId,
        pane_id: &str,
    ) -> Option<(AgentStatus, Option<Instant>)> {
        self.entries
            .get(&(endpoint_id.clone(), pane_id.to_owned()))
            .map(|entry| (entry.status, entry.since))
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

impl App {
    /// Update `agent_status_clock` from the currently projected endpoints.
    pub(crate) fn sync_agent_status_clock(&mut self, now: Instant) {
        self.shell_state
            .agent_status_clock
            .sync(&self.view, &self.projection.endpoints, now);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::time::Duration;

    use super::*;
    use crate::chrome::snapshot::{ClientEndpointStatus, ClientShellAgent, ClientShellSnapshot};

    pub(super) fn endpoint_of(
        endpoint_id: ClientEndpointId,
        agents: &[(&str, AgentStatus, Option<u64>)],
    ) -> ClientShellEndpoint {
        let label = match &endpoint_id {
            ClientEndpointId::Local => "Local".into(),
            ClientEndpointId::Remote(host) => host.clone(),
        };
        let snap = ClientShellSnapshot {
            boot_id: "boot-1".into(),
            revision: 1,
            focused_workspace_id: None,
            focused_tab_id: None,
            focused_pane_id: None,
            tab_bar_right: Vec::new(),
            tab_bar_right_separator: String::new(),
            agent_order: Vec::new(),
            agent_view_label: None,
            workspaces: Vec::new(),
            tabs: Vec::new(),
            panes: Vec::new(),
            agents: agents
                .iter()
                .map(|(pane_id, status, status_ms)| ClientShellAgent {
                    pane_id: (*pane_id).into(),
                    workspace_id: "w1".into(),
                    tab_id: "tab-1".into(),
                    name: None,
                    parent: None,
                    display_agent: None,
                    agent: None,
                    title: None,
                    terminal_title: None,
                    terminal_title_stripped: None,
                    status_msg: None,
                    agent_status: *status,
                    reason: None,
                    status_ms: *status_ms,
                    state_change_seq: 0,
                    state_labels: Vec::new(),
                    tokens: Vec::new(),
                    focused: false,
                    worker_popup: false,
                })
                .collect(),
            commands: Vec::new(),
        };
        ClientShellEndpoint {
            endpoint_id,
            label,
            status: ClientEndpointStatus::Online,
            detail: None,
            snapshot: Some(Box::new(snap)),
            snapshot_generation: Some(1),
            agent_recency: HashMap::new(),
        }
    }

    fn endpoint_with(agents: &[(&str, AgentStatus)]) -> Vec<ClientShellEndpoint> {
        let items: Vec<_> = agents.iter().map(|(id, st)| (*id, *st, None)).collect();
        vec![endpoint_of(ClientEndpointId::Local, &items)]
    }

    #[test]
    fn agent_status_clock_prunes_entries_removed_from_snapshot() {
        let view = View {
            generation: 1,
            core: Some(hc_proto::hello::CoreInfo {
                id: "id-local".into(),
                name: "local".into(),
                hostname: None,
            }),
            ..Default::default()
        };
        let mut clock = AgentStatusClock::default();
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_secs(10);
        let t2 = t1 + Duration::from_secs(10);

        clock.sync(
            &view,
            &endpoint_with(&[("p1", AgentStatus::Working), ("p2", AgentStatus::Working)]),
            t0,
        );
        clock.sync(
            &view,
            &endpoint_with(&[("p1", AgentStatus::Blocked), ("p2", AgentStatus::Idle)]),
            t1,
        );
        assert_eq!(clock.len(), 2);
        assert_eq!(clock.since_map().len(), 2);

        clock.sync(&view, &endpoint_with(&[("p1", AgentStatus::Blocked)]), t2);
        assert_eq!(clock.len(), 1);
        assert_eq!(clock.since_map().len(), 1);
        assert_eq!(clock.status_since(&ClientEndpointId::Local, "p2"), None);
        assert!(
            !clock
                .since_map()
                .contains_key(&(ClientEndpointId::Local, "p2".into()))
        );
        assert_eq!(
            clock.status_since(&ClientEndpointId::Local, "p1"),
            Some((AgentStatus::Blocked, Some(t1)))
        );
    }
}
