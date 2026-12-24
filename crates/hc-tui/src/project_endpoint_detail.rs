//! hc-tui only: what a machine's badge says beyond the reference endpoint
//! state that [`super::remote_status`] picks.
use crate::chrome::snapshot::EndpointDetail;
use crate::sidebar::clean;

/// What a `machine.list` state adds to [`remote_status`]: only a login
/// needs the user; every other down state is shown under its own word.
pub(super) fn remote_detail(state: &str) -> Option<EndpointDetail> {
    match state {
        "connected" | "connecting" => None,
        "needs_login" => Some(EndpointDetail::NeedsLogin),
        other => Some(EndpointDetail::Down(clean(&other.replace('_', " ")))),
    }
}
