//! Tiled terminal sizing policy and local-vs-shared layout origin tracking.
use std::collections::BTreeMap;

use super::pane::{OpenIntent, SizeIntent};
use super::*;
use crate::operations::LocalLayoutEffect;

/// A confirmed local layout mutation waiting for its target terminal to enter
/// the inventory (or ready to apply on the next reconciliation pass).
#[derive(Debug, Clone)]
pub(super) struct PendingLocalEffect {
    pub core: String,
    pub focus: Option<String>,
    pub close_next: Option<String>,
    pub closed: Vec<String>,
    pub geometry_changed: bool,
}

/// Tracks whether the next active-pane open or settled tiled geometry draw was
/// authorized by a deliberate local action or caused by remote shared state.
#[derive(Debug)]
pub(super) struct SizingState {
    core_id: Option<String>,
    bootstrapped: bool,
    focus_intent: SizeIntent,
    geometry_intent: SizeIntent,
    local_focus_epoch: u64,
    submitted_epochs: BTreeMap<u64, u64>,
    pub(super) pending_effect: Option<PendingLocalEffect>,
}

impl SizingState {
    pub(super) fn new() -> Self {
        Self {
            core_id: None,
            bootstrapped: false,
            focus_intent: SizeIntent::Claim,
            geometry_intent: SizeIntent::Claim,
            local_focus_epoch: 0,
            submitted_epochs: BTreeMap::new(),
            pending_effect: None,
        }
    }

    pub(super) fn is_bootstrapped(&self) -> bool {
        self.bootstrapped
    }

    pub(super) fn mark_bootstrapped(&mut self) {
        self.bootstrapped = true;
    }

    /// Deliberate local focus action (tab/pane/workspace/agent navigation,
    /// click, or confirmed local creation/zoom/close). Supersedes any older
    /// pending creation focus so a late RPC result cannot steal focus back.
    pub(super) fn authorize_local_focus(&mut self) {
        self.bootstrapped = true;
        self.focus_intent = SizeIntent::Claim;
        self.geometry_intent = SizeIntent::Claim;
        self.local_focus_epoch = self.local_focus_epoch.saturating_add(1);
        if let Some(effect) = &mut self.pending_effect {
            effect.focus = None;
        }
    }

    /// Deliberate local geometry action (host resize, sidebar toggle/drag,
    /// chrome-layout reload, or confirmed local split/ratio/zoom/close).
    pub(super) fn authorize_local_geometry(&mut self) {
        self.geometry_intent = SizeIntent::Claim;
    }

    /// Remotely induced focus transition (shared document focus, remote-close
    /// fallback, or worker-parent relocation).
    pub(super) fn mark_passive_focus(&mut self) {
        self.focus_intent = SizeIntent::Passive;
    }

    pub(super) fn record_submit(&mut self, seq: u64) {
        self.submitted_epochs.insert(seq, self.local_focus_epoch);
    }

    pub(super) fn record_written(&mut self, seq: u64, core: String, mut effect: LocalLayoutEffect) {
        let submitted = self.submitted_epochs.remove(&seq);
        if submitted.is_some_and(|epoch| epoch < self.local_focus_epoch) {
            // A newer intentional local selection already superseded this
            // operation's focus target; keep geometry/close effects only.
            effect.focus = None;
        }
        if effect.geometry_changed {
            self.geometry_intent = SizeIntent::Claim;
        }
        if effect.focus.is_some() || !effect.closed.is_empty() || effect.geometry_changed {
            self.pending_effect = Some(PendingLocalEffect {
                core,
                focus: effect.focus,
                close_next: effect.close_next,
                closed: effect.closed,
                geometry_changed: effect.geometry_changed,
            });
        }
    }

    pub(super) fn complete_non_written(&mut self, seq: u64) {
        self.submitted_epochs.remove(&seq);
    }

    pub(super) fn on_action_failed(&mut self, seq: u64) {
        self.submitted_epochs.remove(&seq);
        self.pending_effect = None;
    }

    pub(super) fn on_worker_stopped(&mut self) {
        self.submitted_epochs.clear();
        self.pending_effect = None;
    }

    pub(super) fn fence_core(&mut self, current: Option<&str>) {
        if self.core_id.as_deref() != current {
            self.core_id = current.map(str::to_owned);
            self.submitted_epochs.clear();
            self.pending_effect = None;
        }
    }

    /// Consumes the pending focus intent for an actual active-pane retarget.
    /// Resets back to `Claim` afterwards so direct local switches and tests
    /// that mutate `self.focused` directly keep claiming under `"auto"`.
    pub(super) fn take_focus_size_intent(&mut self) -> SizeIntent {
        let size = self.focus_intent;
        self.focus_intent = SizeIntent::Claim;
        size
    }

    /// Returns the sizing intent for the current tiled geometry pass and
    /// consumes local geometry authorization once no write or creation focus
    /// is still settling.
    pub(super) fn take_geometry_size_intent(&mut self, settling: bool) -> SizeIntent {
        let size = self.geometry_intent;
        let awaiting_creation = self
            .pending_effect
            .as_ref()
            .is_some_and(|effect| effect.focus.is_some());
        if !settling && !awaiting_creation {
            self.geometry_intent = SizeIntent::Passive;
            self.bootstrapped = true;
        }
        size
    }
}

fn fresh_open(size: SizeIntent) -> OpenIntent {
    match size {
        SizeIntent::Claim => OpenIntent::LOCAL,
        SizeIntent::Passive => OpenIntent::PASSIVE,
    }
}

impl App {
    /// Open intent for an active tiled pane switch.
    pub(super) fn active_open_intent(&mut self) -> OpenIntent {
        fresh_open(self.sizing.take_focus_size_intent())
    }

    /// Allocation and new-lease open intent for one tiled geometry draw pass.
    pub(super) fn tiled_geometry_intent(&mut self, settling: bool) -> (SizeIntent, OpenIntent) {
        let size = self.sizing.take_geometry_size_intent(settling);
        (size, fresh_open(size))
    }
}
