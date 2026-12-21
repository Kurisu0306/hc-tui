//! Space headers in the grouped agents panel across machines.

use std::collections::{HashMap, HashSet};

use crate::chrome::agent_folds::AgentFolds;
use crate::chrome::snapshot::{ClientEndpointId, ClientShellEndpoint};
use crate::config::AgentPanelSortConfig;
use crate::project::project;
use crate::sidebar::fixture::{agent, machine, view};

/// No space is folded.
#[rustfmt::skip]
fn no_folds() -> AgentFolds<'static> {
    AgentFolds::empty()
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
    .map(|entry| match entry { super::PanelEntry::Space { label, gap, .. } => {
            format!("{}[{label}]", if gap { "~" } else { "" })
        }
        super::PanelEntry::Agent(row) => row.agent.pane_id,
        super::PanelEntry::HelperSummary { parent_pane_id, hidden_count, .. } => {
            format!("+{hidden_count}:{parent_pane_id}")
        }
        super::PanelEntry::PinnedHeader { count, expanded, gap, .. } => {
            format!("{}pinned:{count}:{expanded}", if gap { "~" } else { "" })
        }
        super::PanelEntry::IdleHeader { count, expanded, gap, .. } => {
            format!("{}idle:{count}:{expanded}", if gap { "~" } else { "" })
        }
    }).collect()
}

#[rustfmt::skip]
#[test]
fn space_headers_head_each_machines_space_without_naming_the_machine() {
    assert_eq!(panel(&three_machines(), None, &shell(AgentPanelSortConfig::Spaces, true)), ["[dotfiles]", "t1", "t2",
            "~[dotfiles]", "host-a/t3", "~[proj]", "host-a/t4", "~[proj]", "host-b/t5",]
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

/// The workspace id of `label` on the machine `endpoint_id` names.
#[rustfmt::skip]
fn space_of(endpoints: &[ClientShellEndpoint], endpoint_id: &ClientEndpointId, label: &str) -> String {
    endpoints.iter().find(|endpoint| &endpoint.endpoint_id == endpoint_id)
        .and_then(|endpoint| endpoint.snapshot.as_deref())
        .and_then(|snapshot| snapshot.workspaces.iter().find(|w| w.label == label))
        .unwrap_or_else(|| panic!("no space {label}")).workspace_id.clone()
}

#[rustfmt::skip]
#[test]
fn a_folded_remote_space_keeps_its_header_and_leaves_the_same_named_local_space_open() {
    let endpoints = three_machines();
    let shell = shell(AgentPanelSortConfig::Spaces, true);
    let host_a = ClientEndpointId::Remote("host-a".into());
    let local = HashSet::new();
    let remote = HashMap::from([(host_a.clone(), HashSet::from([space_of(&endpoints, &host_a, "dotfiles")]))]);
    let folds = AgentFolds {
        local: &local, remote: &remote, ..AgentFolds::empty() };
    assert_eq!(panel_with(&endpoints, None, &shell, folds), ["[dotfiles]", "t1", "t2", "~[dotfiles]", "~[proj]",
            "host-a/t4", "~[proj]", "host-b/t5",],
        "host-a's dotfiles keeps only its header; the local dotfiles and host-b's proj stay open"
    );
}

#[rustfmt::skip]
#[test]
fn a_fold_on_one_machine_never_folds_the_same_space_id_on_another() {
    let endpoints = three_machines();
    let shell = shell(AgentPanelSortConfig::Spaces, true);
    let host_b = ClientEndpointId::Remote("host-b".into());
    let local = HashSet::new();
    let remote = HashMap::from([(host_b.clone(), HashSet::from([space_of(&endpoints, &host_b, "proj")]))]);
    let folds = AgentFolds {
        local: &local, remote: &remote, ..AgentFolds::empty() };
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
    shell.fold_worker_helpers = false;
    let depths = |shell: &crate::chrome::ClientShellConfig| {
        super::panel_entries(&endpoints, &ClientEndpointId::Local, None, shell, no_folds()).into_iter()
        .map(|entry| match entry { super::PanelEntry::Space { label, gap, .. } => {
                format!("{}[{label}]", if gap { "~" } else { "" })
            }
            super::PanelEntry::Agent(row) => {
                format!("{} d{}", row.agent.pane_id, row.agent.depth())
            }
            super::PanelEntry::HelperSummary { parent_pane_id, hidden_count, .. } => {
                format!("+{hidden_count}:{parent_pane_id}")
            }
            super::PanelEntry::PinnedHeader { count, expanded, gap, .. } => {
                format!("{}pinned:{count}:{expanded}", if gap { "~" } else { "" })
            }
            super::PanelEntry::IdleHeader { count, expanded, gap, .. } => {
                format!("{}idle:{count}:{expanded}", if gap { "~" } else { "" })
            }
        }).collect::<Vec<_>>()
    };
    assert_eq!(depths(&shell), ["[S]", "t1 d0", "t2 d1", "~[S]", "host-a/t3 d0", "host-a/t4 d1", "~[proj]",
            "host-a/t9 d0",]
    );
    shell.nest_worker_terminals = false;
    assert!(depths(&shell).iter().all(|row| row.starts_with('~') || row.starts_with('[') || row.ends_with("d0")));
}

#[test]
fn agent_entry_index_handles_folded_and_expanded_worker_helpers_across_endpoints() {
    use std::collections::{HashMap, HashSet};
    let terms = vec![
        spaced("t1", "working", "alpha"),
        crate::test_workers::worker(("t2", "w1"), "t1", Some("working"), "codex", 1),
        crate::test_workers::worker(("t3", "w2"), "t1", Some("working"), "codex", 2),
        crate::test_workers::worker(("t4", "blk"), "t2", Some("blocked"), "codex", 3),
        spaced("t5", "working", "beta"),
        spaced("host-a/r1", "working", "alpha"),
        crate::test_workers::worker(
            ("host-a/r2", "rw1"),
            "host-a/r1",
            Some("working"),
            "codex",
            1,
        ),
        crate::test_workers::worker(
            ("host-a/r3", "rblk"),
            "host-a/r1",
            Some("blocked"),
            "codex",
            2,
        ),
    ];
    let endpoints = crate::project::project_with_options(
        &view(terms, vec![machine("host-a", "connected")]),
        Some("t1"),
        crate::structure::ReadOptions { nest_workers: true },
    )
    .endpoints;
    let mut cfg = shell(AgentPanelSortConfig::Spaces, true);
    cfg.nest_worker_terminals = true;
    cfg.fold_worker_helpers = true;
    let host_a = ClientEndpointId::Remote("host-a".into());
    let empty = HashSet::new();
    let empty_remote = HashMap::new();
    let idx = |folds: AgentFolds<'_>, ep: &ClientEndpointId, pane: &str| {
        super::agent_entry_index(
            &endpoints,
            &ClientEndpointId::Local,
            None,
            &cfg,
            folds,
            ep,
            pane,
        )
    };

    // Folded: hidden helpers `t2`, `t3`, and remote `host-a/r2` return `None`; peeking Blocked stay indexed.
    let folded_t4 = idx(no_folds(), &ClientEndpointId::Local, "t4");
    let folded_t5 = idx(no_folds(), &ClientEndpointId::Local, "t5");
    let folded_r1 = idx(no_folds(), &host_a, "host-a/r1");
    let folded_r3 = idx(no_folds(), &host_a, "host-a/r3");
    assert_eq!(idx(no_folds(), &ClientEndpointId::Local, "t1"), Some(1));
    assert_eq!(idx(no_folds(), &ClientEndpointId::Local, "t2"), None);
    assert_eq!(idx(no_folds(), &ClientEndpointId::Local, "t3"), None);
    assert!(folded_t4.is_some());
    assert!(folded_t5.is_some());
    assert_eq!(idx(no_folds(), &host_a, "host-a/r2"), None);
    assert!(folded_r1.is_some());
    assert!(folded_r3.is_some());

    // Expanding local `t1` reveals `t2`/`t3`, shifts downstream `t5` and remote entries by +1, leaves remote folded.
    let local_expanded = HashSet::from(["t1".to_string()]);
    let local_open = AgentFolds {
        local: &empty,
        remote: &empty_remote,
        expanded_helpers_local: &local_expanded,
        expanded_helpers_remote: &empty_remote,
        idle_expanded: false,
        pinned_local: &empty,
        pinned_remote: &empty_remote,
        pinned_expanded: true,
    };
    assert!(idx(local_open, &ClientEndpointId::Local, "t2").is_some());
    assert!(idx(local_open, &ClientEndpointId::Local, "t3").is_some());
    assert_eq!(
        idx(local_open, &ClientEndpointId::Local, "t5"),
        folded_t5.map(|i| i + 1)
    );
    assert_eq!(idx(local_open, &host_a, "host-a/r2"), None);
    assert_eq!(
        idx(local_open, &host_a, "host-a/r1"),
        folded_r1.map(|i| i + 1)
    );

    // Expanding only remote `host-a/r1` leaves local folded while revealing `host-a/r2`.
    let remote_expanded =
        HashMap::from([(host_a.clone(), HashSet::from(["host-a/r1".to_string()]))]);
    let remote_open = AgentFolds {
        local: &empty,
        remote: &empty_remote,
        expanded_helpers_local: &empty,
        expanded_helpers_remote: &remote_expanded,
        idle_expanded: false,
        pinned_local: &empty,
        pinned_remote: &empty_remote,
        pinned_expanded: true,
    };
    assert_eq!(idx(remote_open, &ClientEndpointId::Local, "t2"), None);
    assert_eq!(idx(remote_open, &ClientEndpointId::Local, "t5"), folded_t5);
    assert!(idx(remote_open, &host_a, "host-a/r2").is_some());
}

#[test]
fn agent_entry_index_handles_folded_and_expanded_idle_group() {
    use std::collections::{HashMap, HashSet};
    let terms = vec![
        spaced("t1", "working", "alpha"),
        spaced("m1", "idle", "alpha"),
        crate::test_workers::worker(("m2", "mw"), "m1", Some("working"), "codex", 1),
        spaced("i1", "idle", "alpha"),
        crate::test_workers::worker(("i2", "iw"), "i1", Some("idle"), "codex", 2),
        spaced("host-a/r1", "working", "beta"),
        spaced("host-a/ri1", "idle", "beta"),
    ];
    let endpoints = crate::project::project_with_options(
        &view(terms, vec![machine("host-a", "connected")]),
        Some("t1"),
        crate::structure::ReadOptions { nest_workers: true },
    )
    .endpoints;
    let mut cfg = shell(AgentPanelSortConfig::Spaces, true);
    cfg.nest_worker_terminals = true;
    cfg.fold_worker_helpers = true;
    cfg.fold_idle_agents = true;
    let host_a = ClientEndpointId::Remote("host-a".into());
    let empty = HashSet::new();
    let empty_remote = HashMap::new();
    let idx = |idle_expanded: bool,
               helpers_local: &HashSet<String>,
               ep: &ClientEndpointId,
               pane: &str| {
        let folds = AgentFolds {
            local: &empty,
            remote: &empty_remote,
            expanded_helpers_local: helpers_local,
            expanded_helpers_remote: &empty_remote,
            idle_expanded,
            pinned_local: &empty,
            pinned_remote: &empty_remote,
            pinned_expanded: true,
        };
        super::agent_entry_index(
            &endpoints,
            &ClientEndpointId::Local,
            None,
            &cfg,
            folds,
            ep,
            pane,
        )
    };

    // Collapsed idle group hides all-idle subtrees (`i1`, `i2`, `host-a/ri1`) but keeps mixed `m1`.
    assert!(idx(false, &empty, &ClientEndpointId::Local, "t1").is_some());
    assert!(idx(false, &empty, &ClientEndpointId::Local, "m1").is_some());
    assert_eq!(idx(false, &empty, &ClientEndpointId::Local, "m2"), None);
    assert_eq!(idx(false, &empty, &ClientEndpointId::Local, "i1"), None);
    assert_eq!(idx(false, &empty, &ClientEndpointId::Local, "i2"), None);
    assert!(idx(false, &empty, &host_a, "host-a/r1").is_some());
    assert_eq!(idx(false, &empty, &host_a, "host-a/ri1"), None);

    // Expanded idle group restores idle roots on both endpoints; nested helper still respects helper folds.
    assert!(idx(true, &empty, &ClientEndpointId::Local, "i1").is_some());
    assert_eq!(idx(true, &empty, &ClientEndpointId::Local, "i2"), None);
    assert!(idx(true, &empty, &host_a, "host-a/ri1").is_some());

    let expand_i1 = HashSet::from(["i1".to_string()]);
    assert!(idx(true, &expand_i1, &ClientEndpointId::Local, "i2").is_some());
    assert_eq!(idx(true, &expand_i1, &ClientEndpointId::Local, "m2"), None);
}
