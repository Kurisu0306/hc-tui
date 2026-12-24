// Derived from herdr src/app/api_helpers.rs (pane_agent_status,
// tab_attention_priority) and src/protocol/wire.rs snapshot shape
// (Apache-2.0).
//
//! Projects a `watch::View` into the neutral `ClientShellSnapshot` the
//! ported chrome consumes. Structure comes from `herdr.space`/`herdr.tab`
//! labels with a machine+cwd fallback (the `herdr-app` document reader is
//! M3); status follows the reference `pane_agent_status` mapping — `idle`
//! plus an unseen (`herdr.seen=0`) agent presents as `Done`, matching the
//! reference's detection-plus-seen rule, and core's own `done`/`ready`/
//! `finished` words map to `Done` as documented in docs/parity.md.

use std::collections::BTreeMap;

use hc_proto::terminal::{Status, Terminal};
use hc_proto::watch::{Link, View};

use crate::chrome::snapshot::{
    ClientEndpointId, ClientEndpointStatus, ClientShellAgent, ClientShellEndpoint, ClientShellPane,
    ClientShellSnapshot, ClientShellTab, ClientShellWorkspace, ClientShellWorktree,
};
use crate::chrome::status::{AgentStatus, agent_status_from_word, status_priority};
use crate::sidebar::clean;
use crate::structure::ReadOptions;

#[cfg(test)]
#[path = "project_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "project_title_tests.rs"]
mod title_tests;

#[cfg(test)]
#[path = "project_selection_tests.rs"]
mod selection_tests;

/// Everything the shell needs from one publish: all endpoint rows plus the
/// active endpoint's snapshot the sidebar/tab bar/panes draw.
pub(crate) struct Projection {
    pub endpoints: Vec<ClientShellEndpoint>,
    pub active_endpoint_id: ClientEndpointId,
    /// The active endpoint's snapshot (always present — an empty view still
    /// projects an empty snapshot so the shell renders an idle layout).
    pub snapshot: ClientShellSnapshot,
    pub layouts: BTreeMap<String, crate::structure::TabLayout>,
}

/// One endpoint's raw snapshot plus the tab layouts that describe it.
pub(crate) type EndpointSnapshot = (
    ClientShellSnapshot,
    BTreeMap<String, crate::structure::TabLayout>,
);

/// The resolved agent draw order for ingestion-time receipt allocation:
/// the same `project` traversal the shell draws — hc-tui layout overrides,
/// then the `herdr-app` structure order, then label/repository/cwd
/// fallback — flattened in endpoint order.
///
/// The traversal is a plain `fn` pointer in the watch parameters, so it
/// cannot carry `ui.nest_worker_terminals`: it always ranks workers in the
/// flat order.
pub(crate) fn agent_traversal(view: &View) -> Vec<String> {
    project_with_options(view, None, ReadOptions::default())
        .endpoints
        .iter()
        .flat_map(|endpoint| {
            endpoint
                .snapshot
                .iter()
                .flat_map(|snapshot| snapshot.agent_order.iter().cloned())
        })
        .collect()
}

/// The machine part of an address: `host-b` of `host-b/t7`, `None` for a
/// bare local `t7`.
pub(crate) fn machine_of(address: &str) -> Option<&str> {
    address.split_once('/').map(|(prefix, _)| prefix)
}

/// Terminal number for ordering: `t7` → 7; anything else sorts last.
pub(crate) fn term_num(address: &str) -> u64 {
    let local = address.rsplit('/').next().unwrap_or(address);
    local
        .strip_prefix('t')
        .and_then(|n| n.parse().ok())
        .unwrap_or(u64::MAX)
}

/// The raw terminal-status winner, including for panes without a live agent.
pub(crate) fn effective_status(term: &Terminal) -> Option<&Status> {
    let effective = crate::sidebar::effective(term)?;
    match &effective.record {
        Some(name) => term.records.get(name.as_str()),
        None => term.status.as_ref(),
    }
}

#[derive(Clone, Copy)]
struct AgentRecord<'a> {
    id: Option<&'a str>,
    state: AgentStatus,
}

impl AgentRecord<'_> {
    fn status(self, term: &Terminal) -> Option<&Status> {
        match self.id {
            Some(id) => term.records.get(id),
            None => term.status.as_ref(),
        }
    }
}

/// Select an agent record without changing raw terminal-status urgency,
/// reading each record's word through `to_status`.
fn agent_record(term: &Terminal, to_status: fn(&str) -> AgentStatus) -> Option<AgentRecord<'_>> {
    let root = term.status.iter().map(|status| (None, status));
    let named = term
        .records
        .iter()
        .map(|(id, status)| (Some(id.as_str()), status));
    let mut best = None;
    for (id, status) in root.chain(named) {
        let state = to_status(&status.state);
        // Mirror sidebar urgency within each group; only Unknown is demoted.
        let urgency = match status.state.as_str() {
            "blocked" => 70,
            "error" => 60,
            "working" => 40,
            "done" => 20,
            "idle" => 10,
            _ => 30,
        };
        let key = (state != AgentStatus::Unknown, urgency);
        if best.as_ref().is_none_or(|(previous, _)| key > *previous) {
            best = Some((key, AgentRecord { id, state }));
        }
    }
    best.map(|(_, record)| record)
}

/// The space a terminal belongs to: `herdr.space`, else its cwd. The key
/// keeps the full cwd so basenames colliding stay distinct; the label is
/// what the workspace row displays.
pub(crate) fn space_of(term: &Terminal) -> (String, String) {
    if let Some(space) = term.labels.get("herdr.space") {
        // Length-prefixed raw key: `space:a/tab:b` + tab `c` can never
        // collide with space `a` + tab `b/tab:c`.
        return (format!("space:{}:{}", space.len(), space), clean(space));
    }
    if let Some(identity) = repository::space_identity(term) {
        return identity;
    }
    let cwd = repository::folder(term);
    let base = cwd
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|b| !b.is_empty())
        .unwrap_or(cwd);
    (format!("cwd:{}:{}", cwd.len(), cwd), clean(base))
}

#[path = "project_repository.rs"]
pub(crate) mod repository;

/// The tab a terminal belongs to inside its space: `herdr.tab`, else the
/// workspace's single default tab. The key is length-prefixed raw text —
/// injective across delimiter-bearing labels — and the unlabelled default
/// gets a disjoint marker so an explicit `default` label never merges.
pub(crate) fn tab_key_of(term: &Terminal) -> String {
    match term.labels.get("herdr.tab") {
        Some(tab) => format!("tab:{}:{}", tab.len(), tab),
        None => "tab:!default".to_string(),
    }
}

/// Only live processes carrying current root or named status count as agents.
/// Historical `reported` provenance alone does not establish current identity.
/// A hibernated pane keeps its row: its agent is stopped, not gone.
fn is_agent(term: &Terminal) -> bool {
    term.is_live_reporter() || crate::hibernate::Hibernation::of(term).is_some()
}

/// Local endpoint status from the subscription link; remotes keep
/// `machine.list`'s own words. A dead stream reports `Reconnecting`.
fn local_status(view: &View) -> ClientEndpointStatus {
    if view.inventory.is_offline() {
        return ClientEndpointStatus::Reconnecting;
    }
    match &view.link {
        Link::Online | Link::Static { .. } => ClientEndpointStatus::Online,
        Link::Connecting { attempt } if *attempt <= 1 => ClientEndpointStatus::Connecting,
        Link::Connecting { .. } | Link::Offline { .. } => ClientEndpointStatus::Reconnecting,
        Link::Stopped => ClientEndpointStatus::Disabled,
    }
}

/// The endpoint-owned recency map `aggregate_agent_rows` sorts on:
/// each agent's observed status-change chronology (`state_change_seq`).
fn recency_of(snapshot: &ClientShellSnapshot) -> std::collections::HashMap<String, u64> {
    snapshot
        .agents
        .iter()
        .map(|a| (a.pane_id.clone(), a.state_change_seq))
        .collect()
}

fn remote_status(state: &str) -> ClientEndpointStatus {
    match state {
        "connected" => ClientEndpointStatus::Online,
        "connecting" => ClientEndpointStatus::Connecting,
        _ => ClientEndpointStatus::Attention,
    }
}

/// Project the whole view: local endpoint first (always — it owns the
/// active snapshot), then `machine.list` entries and stray prefixes,
/// remote rows sorted by name like the previous sidebar's grouping.
#[cfg(test)]
pub(crate) fn project(view: &View, selected: Option<&str>) -> Projection {
    project_with_options(view, selected, ReadOptions::default())
}

/// The projection loop with the per-endpoint builder injected: `build`
/// gets a machine key (`None` = local), that endpoint's filtered
/// terminals and its effective selection, and returns its raw snapshot +
/// tab layouts. `ProjectCache` reuses untouched endpoints through here.
pub(crate) fn project_with(
    view: &View,
    selected: Option<&str>,
    own: &crate::structure::Document,
    mut build: impl FnMut(Option<&str>, &[&Terminal], Option<&str>) -> EndpointSnapshot,
) -> Projection {
    // Source client/shell/endpoints.rs local_endpoint has a fixed label.
    let local_name = "Local".to_string();

    let stream_offline =
        !matches!(view.link, Link::Online | Link::Static { .. }) || view.inventory.is_offline();
    // `machine.list` refreshes over rpc; the terminal stream does not —
    // a dead rpc lane dims remote rows while their terminals stay live.
    let rpc_offline = matches!(view.rpc, Link::Offline { .. } | Link::Stopped);

    let mut by_machine: BTreeMap<String, Vec<&Terminal>> = BTreeMap::new();
    for term in view.inventory.terminals().values() {
        if !projected(term, &own.closed) {
            continue;
        }
        let key = machine_of(&term.address).unwrap_or("").to_string();
        by_machine.entry(key).or_default().push(term);
    }

    let machine_states: BTreeMap<&str, &hc_proto::machine::MachineView> = view
        .machines
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|m| (m.name.as_str(), m))
        .collect();

    // The active endpoint is whichever machine owns the selected terminal;
    // default local so the local snapshot always drives the shell.
    let selected_machine = selected.and_then(machine_of).map(str::to_string);
    let active_endpoint_id = selected_machine
        .clone()
        .map(ClientEndpointId::Remote)
        .unwrap_or(ClientEndpointId::Local);

    let mut endpoints = Vec::new();
    let local_terms = by_machine.remove("").unwrap_or_default();
    // A remote selection can never match a local bare `tN`, so focus ids
    // land only where the selected terminal actually lives.
    let (local_snapshot, mut layouts) = build(None, &local_terms, selected);
    let mut active_snapshot = local_snapshot.clone();
    let local_recency = recency_of(&local_snapshot);
    endpoints.push(ClientShellEndpoint {
        endpoint_id: ClientEndpointId::Local,
        label: clean(&local_name),
        status: local_status(view),
        detail: None,
        snapshot: Some(Box::new(local_snapshot)),
        snapshot_generation: Some(view.generation),
        agent_recency: local_recency,
    });

    let mut remote_names: Vec<String> = view
        .machines
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter(|m| !m.temporary || selected_machine.as_deref() == Some(m.name.as_str()))
        .map(|m| m.name.clone())
        .chain(
            by_machine
                .keys()
                .filter(|key| !machine_states.contains_key(key.as_str()))
                .cloned(),
        )
        .collect();
    remote_names.sort();
    remote_names.dedup();
    for name in remote_names {
        let terms = by_machine.remove(&name).unwrap_or_default();
        let listed = machine_states.get(name.as_str()).map(|m| m.state.as_str());
        let (status, detail) = if stream_offline {
            (ClientEndpointStatus::Reconnecting, None)
        } else if rpc_offline {
            (ClientEndpointStatus::Attention, None)
        } else {
            (
                remote_status(listed.unwrap_or("unlisted")),
                listed.and_then(remote_detail),
            )
        };
        let selected_here = selected.filter(|address| terms.iter().any(|t| t.address == *address));
        let (snapshot, remote_layouts) = build(Some(&name), &terms, selected_here);
        if selected_machine.as_deref() == Some(&name) {
            layouts = remote_layouts;
        }
        let recency = recency_of(&snapshot);
        // A machine that is not Online and has no terminals has nothing
        // cached to show: herdr's endpoint without a snapshot.
        let nothing_cached = status != ClientEndpointStatus::Online && snapshot.panes.is_empty();
        if nothing_cached && selected_machine.as_deref() == Some(&name) {
            active_snapshot = snapshot.clone();
        }
        endpoints.push(ClientShellEndpoint {
            endpoint_id: ClientEndpointId::Remote(name.clone()),
            label: clean(&name),
            status,
            detail,
            snapshot: (!nothing_cached).then(|| Box::new(snapshot)),
            snapshot_generation: Some(view.generation),
            agent_recency: recency,
        });
    }

    // The active snapshot: the selected machine's when remote, else local.
    let snapshot = if matches!(active_endpoint_id, ClientEndpointId::Remote(_)) {
        endpoints
            .iter()
            .find(|e| e.endpoint_id == active_endpoint_id)
            .and_then(|e| e.snapshot.as_deref().cloned())
            .unwrap_or(active_snapshot)
    } else {
        active_snapshot
    };

    Projection {
        endpoints,
        active_endpoint_id,
        snapshot,
        layouts,
    }
}

#[path = "project_endpoint_detail.rs"]
mod endpoint_detail;
use endpoint_detail::remote_detail;
#[path = "project_cache.rs"]
pub(crate) mod cache;
#[path = "project_options.rs"]
mod options;
pub(crate) use options::{project_with_options, projected};
#[path = "project_snapshot.rs"]
mod snapshot_builder;
#[path = "project_worker_rows.rs"]
mod worker_rows;
#[cfg(test)]
use snapshot_builder::endpoint_snapshot;
use snapshot_builder::structured_snapshot_from_spaces;

pub(crate) fn layout_key(machine: Option<&str>, id: &str) -> String {
    let machine = machine.unwrap_or_default();
    format!("{}:{machine}/{id}", machine.len())
}

pub(crate) fn layout_document(view: &View) -> Result<crate::structure::Document, String> {
    let key = hc_proto::watch::DocKey {
        machine: None,
        name: "hc-tui".into(),
    };
    crate::structure::Document::decode_ref(
        view.documents
            .get(&key)
            .map(|d| &d.value)
            .unwrap_or(&NULL_DOC),
    )
}

/// A missing `herdr-app` read and an explicit `null` are the same input.
static NULL_DOC: serde_json::Value = serde_json::Value::Null;

fn app_document<'a>(view: &'a View, machine: Option<&str>) -> &'a serde_json::Value {
    let key = hc_proto::watch::DocKey {
        machine: machine.map(str::to_owned),
        name: "herdr-app".into(),
    };
    view.documents
        .get(&key)
        .map(|d| &d.value)
        .unwrap_or(&NULL_DOC)
}

#[cfg(test)]
#[path = "project_structure_tests.rs"]
mod structure_tests;

#[cfg(test)]
#[path = "project_worker_tests.rs"]
mod worker_tests;

#[cfg(test)]
#[path = "project_uncached_tests.rs"]
mod uncached_tests;
