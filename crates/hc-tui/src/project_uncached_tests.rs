use super::*;
use crate::sidebar::fixture::{machine, term, view};

/// Local `t1` plus `host-a` listed in `state` with no terminals, the
/// selection still on its vanished `host-a/t3`.
fn project_without_terminals(state: &str) -> Projection {
    let v = view(vec![term("t1")], vec![machine("host-a", state)]);
    project(&v, Some("host-a/t3"))
}

fn host_a(projection: &Projection) -> &ClientShellEndpoint {
    projection
        .endpoints
        .iter()
        .find(|endpoint| endpoint.endpoint_id == ClientEndpointId::Remote("host-a".into()))
        .unwrap()
}

#[test]
fn a_not_online_machine_without_terminals_has_no_snapshot() {
    for (state, status) in [
        ("connecting", ClientEndpointStatus::Connecting),
        ("failed", ClientEndpointStatus::Attention),
    ] {
        let projection = project_without_terminals(state);
        let endpoint = host_a(&projection);
        assert_eq!(endpoint.status, status);
        assert!(endpoint.snapshot.is_none(), "{state}");
        // The active endpoint stays the selected machine and never
        // borrows the local snapshot.
        assert_eq!(
            projection.active_endpoint_id,
            ClientEndpointId::Remote("host-a".into())
        );
        assert!(projection.snapshot.panes.is_empty(), "{state}");
    }
}

#[test]
fn an_online_machine_without_terminals_keeps_its_snapshot() {
    let projection = project_without_terminals("connected");
    assert!(host_a(&projection).snapshot.is_some());
}

#[test]
fn a_not_online_machine_with_terminals_keeps_its_snapshot() {
    let v = view(
        vec![term("t1"), term("host-a/t3")],
        vec![machine("host-a", "connecting")],
    );
    let projection = project(&v, Some("host-a/t3"));
    assert!(host_a(&projection).snapshot.is_some());
}

#[test]
fn the_local_endpoint_always_has_a_snapshot() {
    let v = view(vec![], vec![machine("host-a", "connecting")]);
    let projection = project(&v, None);
    assert!(projection.endpoints[0].snapshot.is_some());
}
