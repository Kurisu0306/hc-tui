//! An empty core gets a default workspace while a client is attached — herdr
//! 0.9.5's `ensure_default_workspace` (src/app/mod.rs), which its server runs
//! on connect and after every workspace loss. The hc core starts nothing on
//! its own, so the client asks for it.
use super::{App, Instant};
use crate::operations::Action;
use hc_proto::watch::Link;
use std::time::Duration;

/// A default workspace gone sooner than this did not run a usable shell:
/// starting the next one would only loop.
const MIN_LIFE: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct DefaultWorkspace {
    /// The core whose present lack of workspaces was already answered. One
    /// attempt each time the last workspace goes, whatever its outcome.
    answered: Option<String>,
    pub(super) requested: Option<Instant>,
}

impl App {
    /// Create a workspace when the connected core has none and no known
    /// machine does either. Runs after every publish and action result.
    pub(super) fn ensure_default_workspace(&mut self) {
        let online =
            matches!(self.view.link, Link::Online) && matches!(self.view.rpc, Link::Online);
        let creating = self.pending_actions > 0 || self.sizing.awaits_creation();
        if !online || creating || self.operations.is_none() {
            return;
        }
        let Some(core) = self.view.core.as_ref().map(|c| c.id.clone()) else {
            return;
        };
        if self
            .projection
            .endpoints
            .iter()
            .filter_map(|e| e.snapshot.as_deref())
            .any(|s| !s.workspaces.is_empty())
        {
            self.default_workspace.answered = None;
            return;
        }
        // A machine still being dialled may bring its workspaces along. So may
        // a list not read yet, unless the core has no machines to list.
        let settled = match &self.view.machines {
            Some(machines) => machines.iter().all(|m| m.state != "connecting"),
            None => self.view.machines_unsupported,
        };
        if !settled || self.default_workspace.answered.as_ref() == Some(&core) {
            return;
        }
        self.default_workspace.answered = Some(core);
        let now = Instant::now();
        let last = self.default_workspace.requested.replace(now);
        if last.is_some_and(|at| now.duration_since(at) < MIN_LIFE) {
            return;
        }
        match self.workspace_creation_on_machine(None) {
            Ok((mut creation, _)) => {
                creation.only_if_empty = Some(self.incarnations());
                self.submit_action(Action::Create(Box::new(creation)));
            }
            Err(error) => self.show_notice("New workspace unavailable", &error),
        }
    }
}
