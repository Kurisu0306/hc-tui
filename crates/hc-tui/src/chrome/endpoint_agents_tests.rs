//! Space headers in the grouped agents panel across machines.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use crate::chrome::agent_folds::AgentFolds;
use crate::chrome::snapshot::{ClientEndpointId, ClientShellEndpoint};
use crate::config::AgentPanelSortConfig;
use crate::project::project;
use crate::sidebar::fixture::{agent, machine, view};

/// No space is folded.
#[rustfmt::skip]
fn no_folds() -> AgentFolds<'static> {
    static LOCAL: LazyLock<HashSet<String>> = LazyLock::new(HashSet::new);
    static REMOTE: LazyLock<HashMap<ClientEndpointId, HashSet<String>>> = LazyLock::new(HashMap::new);
    AgentFolds {
        local: &LOCAL, remote: &REMOTE, filter: None, }
}

#[rustfmt::skip]
fn shell(sort: AgentPanelSortConfig, space_headers: bool) -> crate::chrome::ClientShellConfig {
    let mut shell = crate::chrome::ClientShellConfig::from_config(&crate::config::Config::default(), None, None,
        std::path::PathBuf::new());
    shell.agent_panel_sort = sort;
    shell.agent_panel_space_headers = space_headers;
    shell
}

#[rustfmt::skip]
fn spaced(address: &str, word: &str, space: &str) -> hc_proto::terminal::Terminal {
    let mut agent = agent(address, word);
    agent.labels.insert("herdr.space".into(), space.into());
    agent
}

/// Local `dotfiles` (t1, t2), host-a `dotfiles` (t3) and `proj` (t4),
/// host-b `proj` (t5): each machine boundary falls between two spaces
/// of the same name, so only the machine tells the groups apart.
#[rustfmt::skip]
fn three_machines() -> Vec<ClientShellEndpoint> {
    let terms = vec![spaced("t1", "idle", "dotfiles"), spaced("t2", "working", "dotfiles"),
        spaced("host-a/t3", "blocked", "dotfiles"), spaced("host-a/t4", "idle", "proj"),
        spaced("host-b/t5", "idle", "proj"),];
    let machines = vec![machine("host-a", "connected"), machine("host-b", "connected"),];
    project(&view(terms, machines), Some("t1")).endpoints
}

#[rustfmt::skip]
fn panel(endpoints: &[ClientShellEndpoint], agent_view_label: Option<&str>, shell: &crate::chrome::ClientShellConfig,
) -> Vec<String> {
    panel_with(endpoints, agent_view_label, shell, no_folds())
}

#[rustfmt::skip]
fn panel_with(endpoints: &[ClientShellEndpoint], agent_view_label: Option<&str>,
    shell: &crate::chrome::ClientShellConfig, folds: AgentFolds<'_>) -> Vec<String> {
    super::panel_entries(endpoints, &ClientEndpointId::Local, agent_view_label, shell, folds).into_iter()
    .map(|entry| match entry { super::PanelEntry::Space { header, .. } => format!("[{}]", header.label),
        super::PanelEntry::Agent(row) => row.agent.pane_id, }).collect()
}

#[rustfmt::skip]
#[test]
fn space_headers_head_each_machines_space_and_name_the_machine() {
    assert_eq!(panel(&three_machines(), None, &shell(AgentPanelSortConfig::Spaces, true)), ["[Local · dotfiles]",
            "t1", "t2", "[host-a · dotfiles]", "host-a/t3", "[host-a · proj]", "host-a/t4", "[host-b · proj]",
            "host-b/t5",]
    );
}

#[rustfmt::skip]
#[test]
fn multi_machine_panel_has_no_headers_unless_asked() {
    assert_eq!(panel(&three_machines(), None, &shell(AgentPanelSortConfig::Spaces, false)),
        ["t1", "t2", "host-a/t3", "host-a/t4", "host-b/t5"]
    );
}

#[rustfmt::skip]
#[test]
fn multi_machine_priority_panel_stays_flat_with_space_headers_on() {
    let rows = panel(&three_machines(), None, &shell(AgentPanelSortConfig::Priority, true));
    assert_eq!(rows.len(), 5);
    assert!(rows.iter().all(|row| !row.contains('[')), "{rows:?}"); }

#[test]
fn multi_machine_agent_view_stays_flat_with_space_headers_on() {
    assert_eq!(
        panel(
            &three_machines(),
            Some("blocked"),
            &shell(AgentPanelSortConfig::Spaces, true)
        ),
        ["t1", "t2", "host-a/t3", "host-a/t4", "host-b/t5"]
    );
}

#[rustfmt::skip]
#[test]
fn agent_entry_index_counts_the_space_headers_above_it() {
    let endpoints = three_machines();
    let index = |space_headers: bool| {
        super::agent_entry_index(&endpoints, &ClientEndpointId::Local, None,
            &shell(AgentPanelSortConfig::Spaces, space_headers), no_folds(), &ClientEndpointId::Remote("host-b".into()),
            "host-b/t5")
    };
    assert_eq!(index(true), Some(8));
    assert_eq!(index(false), Some(4));
    assert_eq!(super::agent_entry_index(&endpoints, &ClientEndpointId::Local, None,
            &shell(AgentPanelSortConfig::Spaces, true), no_folds(), &ClientEndpointId::Remote("host-a".into()),
            "host-b/t5"), None, "an agent is matched on its machine as well as its pane"
    );
}

#[rustfmt::skip]
#[test]
fn a_folded_remote_space_keeps_its_header_and_leaves_the_same_named_local_space_open() {
    let endpoints = three_machines();
    let shell = shell(AgentPanelSortConfig::Spaces, true);
    let host_a = ClientEndpointId::Remote("host-a".into());
    let local = HashSet::new();
    let remote = HashMap::from([(host_a.clone(), HashSet::from(["dotfiles".to_owned()]))]);
    let folds = AgentFolds {
        local: &local, remote: &remote, filter: None, };
    assert_eq!(panel_with(&endpoints, None, &shell, folds), ["[Local · dotfiles]", "t1", "t2", "[host-a · dotfiles]",
            "[host-a · proj]", "host-a/t4", "[host-b · proj]", "host-b/t5",],
        "host-a's dotfiles keeps only its header; the local dotfiles and host-b's proj stay open"
    );
}

#[rustfmt::skip]
#[test]
fn a_fold_on_one_machine_never_folds_the_same_named_space_on_another() {
    let endpoints = three_machines();
    let shell = shell(AgentPanelSortConfig::Spaces, true);
    let host_b = ClientEndpointId::Remote("host-b".into());
    let local = HashSet::new();
    let remote = HashMap::from([(host_b.clone(), HashSet::from(["proj".to_owned()]))]);
    let folds = AgentFolds {
        local: &local, remote: &remote, filter: None, };
    let rows = panel_with(&endpoints, None, &shell, folds);
    assert!(rows.contains(&"host-a/t4".to_owned()), "{rows:?}");
    assert!(!rows.contains(&"host-b/t5".to_owned()), "{rows:?}");
}

#[rustfmt::skip]
#[test]
fn workers_nest_under_their_own_machines_parent_and_never_across_machines() {
    let worker = |address: &str, parent: &str, created_ms: u64| {
        let mut worker = agent(address, "idle");
        worker.parent = Some(parent.into());
        worker.created_ms = created_ms;
        worker
    };
    let terms = vec![spaced("t1", "idle", "S"), worker("t2", "t1", 1), spaced("host-a/t3", "idle", "S"),
        worker("host-a/t4", "host-a/t3", 1),
        // Its parent lives on another machine: flat, in a space of its own.
        worker("host-a/t9", "t1", 2),];
    let machines = vec![machine("host-a", "connected")];
    let nest = crate::structure::ReadOptions { nest_workers: true };
    let endpoints = crate::project::project_with_options(&view(terms, machines), Some("t1"), nest).endpoints;
    let mut shell = shell(AgentPanelSortConfig::Spaces, true);
    shell.nest_worker_terminals = true;
    let depths = |shell: &crate::chrome::ClientShellConfig| {
        super::panel_entries(&endpoints, &ClientEndpointId::Local, None, shell, no_folds()).into_iter()
        .map(|entry| match entry { super::PanelEntry::Space { header, .. } => format!("[{}]", header.label),
            super::PanelEntry::Agent(row) => {
                format!("{} d{}", row.agent.pane_id, row.agent.depth())
            }
        }).collect::<Vec<_>>()
    };
    assert_eq!(depths(&shell), ["[Local · S]", "t1 d0", "t2 d1", "[host-a · S]", "host-a/t3 d0", "host-a/t4 d1",
            "[host-a · proj]", "host-a/t9 d0",]
    );
    shell.nest_worker_terminals = false;
    assert!(depths(&shell).iter().all(|row| row.starts_with('[') || row.ends_with("d0"))); }
