//! Mobile switcher agent rows: a hidden worker leads with its own name, as
//! the agents panel does, rather than its parent's space.
use crate::chrome::agent_tree_fixture::{NEST, config, plan_terminals};
use crate::chrome::snapshot::{ClientEndpointId, ClientEndpointStatus, ClientShellEndpoint};
use crate::config::AgentPanelSortConfig::Spaces;
use crate::project::project_with_options;
use crate::sidebar::fixture::view;

#[rustfmt::skip]
fn text(item: &crate::chrome::mobile::MobileItem) -> String {
    item.lines.iter().map(|line| { line.spans.iter().map(|span| span.content.as_ref()).collect::<String>() })
        .collect::<Vec<_>>().join("\n")
}

#[rustfmt::skip]
#[test]
fn a_hidden_workers_mobile_row_leads_with_its_own_name() {
    let snapshot = project_with_options(&view(plan_terminals(), vec![]), Some("t1"), NEST).snapshot;
    let endpoint = ClientShellEndpoint {
        endpoint_id: ClientEndpointId::Local, label: "local".into(), status: ClientEndpointStatus::Online, detail: None,
        snapshot: Some(Box::new(snapshot.clone())), snapshot_generation: Some(1), agent_recency: Default::default(), };
    let endpoints = vec![endpoint];
    let items = super::mobile_items(&snapshot, &endpoints, &ClientEndpointId::Local, &config(Spaces, true), None, 80,
        crate::chrome::agent_folds::AgentFolds::empty());
    let worker = items.iter().find(|item| { matches!(&item.target,
                Some(crate::chrome::render::ClientMobileTarget::Agent { pane_id, .. })
                    if pane_id == "t2"
            )
        }).expect("the worker has a mobile row");
    let text = text(worker);
    let first = text.lines().next().unwrap();
    assert!(first.contains("task-1"), "{text}");
    assert!(!first.contains("acme-shop"), "{text}");
    assert!(!text.lines().nth(1).unwrap().contains("task-1"), "{text}");
}
