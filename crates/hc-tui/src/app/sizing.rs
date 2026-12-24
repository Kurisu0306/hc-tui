//! Zero-config tiled terminal sizing ownership and local-vs-shared layout tracking.
//!
//! Each client tracks which terminals it currently owns for PTY sizing (ones
//! created locally or explicitly claimed via human input / `take_control`,
//! with no foreign size change observed since). Single-client creations,
//! window resizes, sidebar drags, splits, and tab switches resize seamlessly,
//! while viewing or resizing around another client's terminal stays passive
//! until the user types or clicks to take control.
use std::collections::{BTreeMap, BTreeSet};

use super::pane::{OpenIntent, Pane, SizeIntent};
use super::*;
use crate::operations::LocalLayoutEffect;

/// A confirmed local layout mutation waiting for its target terminal to enter
/// the inventory (or ready to apply on the next reconciliation pass).
#[derive(Debug, Clone)]
pub(super) struct PendingLocalEffect {
    pub core: String,
    pub focus: Option<String>,
    pub claim_focus: bool,
    pub close_next: Option<String>,
    pub closed: Vec<String>,
    pub geometry_changed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OwnedSize {
    /// Grid last requested on the wire by this client.
    requested: (u16, u16),
    /// Previous inventory grid before our latest request, retained while the
    /// watcher inventory may still report the pre-resize grid.
    previous: Option<(u16, u16)>,
    /// Outer tile inner grid (`pane_inner_rect(info.rect, info.borders)`) when
    /// this client last sized the terminal, before scrollbar-gutter reservation.
    tile: Option<(u16, u16)>,
}

/// Tracks per-terminal PTY size ownership and pending local layout intent.
#[derive(Debug)]
pub(super) struct SizingState {
    core_id: Option<String>,
    bootstrapped: bool,
    owned: BTreeMap<String, OwnedSize>,
    claim_next: BTreeSet<String>,
    local_focus_switch: bool,
    local_geometry: bool,
    local_layout_geometry: bool,
    local_focus_epoch: u64,
    submitted_epochs: BTreeMap<u64, u64>,
    pub(super) pending_effect: Option<PendingLocalEffect>,
}

impl SizingState {
    pub(super) fn new() -> Self {
        Self {
            core_id: None,
            bootstrapped: false,
            owned: BTreeMap::new(),
            claim_next: BTreeSet::new(),
            local_focus_switch: false,
            local_geometry: false,
            local_layout_geometry: false,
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
    /// click, or confirmed local action). Supersedes any older pending
    /// creation focus so a late RPC result cannot steal focus back.
    ///
    /// Switching to an existing terminal claims size only if this client still
    /// owns that terminal's size; unowned terminals open passively.
    pub(super) fn authorize_local_focus(&mut self) {
        self.bootstrapped = true;
        self.local_focus_switch = true;
        self.local_geometry = true;
        self.local_focus_epoch = self.local_focus_epoch.saturating_add(1);
        if let Some(effect) = &mut self.pending_effect {
            effect.focus = None;
            effect.claim_focus = false;
        }
    }

    /// Authorizes a specific terminal (new tab/workspace/split, kept worker,
    /// or local zoom target) to claim PTY size immediately on its next open.
    pub(super) fn authorize_claim_terminal(&mut self, terminal: &str) {
        self.bootstrapped = true;
        self.claim_next.insert(terminal.to_owned());
    }

    /// Deliberate local geometry action (host resize, sidebar toggle/drag,
    /// chrome-layout reload). Resizes terminals currently owned by this client
    /// without stealing foreign-owned panes.
    pub(super) fn authorize_local_geometry(&mut self) {
        self.local_geometry = true;
    }

    /// Explicit local layout mutation on the focused tab (split, ratio drag,
    /// zoom, or local close). Authorizes sizing the visible panes of that tab
    /// once the write settles.
    pub(super) fn authorize_local_layout_geometry(&mut self) {
        self.local_geometry = true;
        self.local_layout_geometry = true;
    }

    /// Remotely induced or fallback focus transition (startup bootstrap,
    /// remote-close fallback, zoom-cover fallback, worker-parent relocation).
    pub(super) fn mark_passive_focus(&mut self) {
        self.local_focus_switch = false;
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
            effect.claim_focus = false;
        }
        if effect.geometry_changed {
            self.authorize_local_layout_geometry();
        }
        if effect.claim_focus
            && let Some(target) = &effect.focus
        {
            self.claim_next.insert(target.clone());
        }
        if effect.focus.is_some() || !effect.closed.is_empty() || effect.geometry_changed {
            self.pending_effect = Some(PendingLocalEffect {
                core,
                focus: effect.focus,
                claim_focus: effect.claim_focus,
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
        match (&self.core_id, current) {
            (Some(old), Some(new)) if old == new => {}
            (None, Some(new)) => {
                self.core_id = Some(new.to_owned());
            }
            (None, None) => {}
            _ => {
                self.core_id = current.map(str::to_owned);
                self.owned.clear();
                self.claim_next.clear();
                self.submitted_epochs.clear();
                self.pending_effect = None;
            }
        }
    }

    /// Reconciles local size ownership with the active pane, background size
    /// leases, and watcher inventory. The active pane is authoritative over
    /// any lagging `SizeLease` for the same terminal.
    pub(super) fn sync_ownership(
        &mut self,
        pane: &Pane,
        leases: &BTreeMap<String, Pane>,
        view: &View,
    ) {
        let mut live_owned = BTreeSet::new();
        let focused_target = pane.target().map(str::to_owned);

        let mut observe_pane = |p: &Pane| {
            if let Some((id, grid)) = p.size_owned_grid() {
                live_owned.insert(id.to_owned());
                self.record_claimed(id, grid, view);
            } else if let Some(id) = p.is_passive_size()
                && !live_owned.contains(id)
            {
                self.owned.remove(id);
            }
        };

        observe_pane(pane);
        for (id, lease) in leases {
            if focused_target.as_deref() == Some(id.as_str()) {
                continue;
            }
            observe_pane(lease);
        }

        self.owned.retain(|id, entry| {
            if live_owned.contains(id) {
                return true;
            }
            let Some(term) = view.inventory.get(id) else {
                return false;
            };
            let inv_grid = (term.cols.max(1), term.rows.max(1));
            if inv_grid == entry.requested {
                entry.previous = None;
                true
            } else {
                entry.previous == Some(inv_grid)
            }
        });
    }

    /// Records that this client actively claimed `terminal` at `grid`.
    pub(super) fn record_claimed(&mut self, terminal: &str, grid: (u16, u16), view: &View) {
        let inv_grid = view
            .inventory
            .get(terminal)
            .map(|term| (term.cols.max(1), term.rows.max(1)));
        match self.owned.get_mut(terminal) {
            Some(entry) => {
                if entry.requested != grid {
                    entry.previous = Some(entry.requested);
                    entry.requested = grid;
                    entry.tile = None;
                } else if inv_grid == Some(grid) {
                    entry.previous = None;
                }
            }
            None => {
                self.owned.insert(
                    terminal.to_owned(),
                    OwnedSize {
                        requested: grid,
                        previous: inv_grid.filter(|&g| g != grid),
                        tile: None,
                    },
                );
            }
        }
    }

    fn record_claimed_tile(
        &mut self,
        terminal: &str,
        grid: (u16, u16),
        tile: (u16, u16),
        view: &View,
    ) {
        self.record_claimed(terminal, grid, view);
        if let Some(entry) = self.owned.get_mut(terminal) {
            entry.tile = Some(tile);
        }
    }

    /// Consumes the pending focus intent for an active-pane retarget.
    /// Claims only when `target` is newly created/authorized or was already
    /// locally size-owned during a deliberate local switch.
    pub(super) fn take_active_open_intent(
        &mut self,
        target: Option<&str>,
        alloc: (u16, u16),
        view: &View,
    ) -> OpenIntent {
        let local_switch = std::mem::replace(&mut self.local_focus_switch, true);
        let Some(target) = target else {
            return OpenIntent::PASSIVE;
        };
        let authorized = self.claim_next.remove(target);
        let owned = self.owned.contains_key(target);
        if authorized || (local_switch && owned) {
            self.record_claimed(target, alloc, view);
            OpenIntent::LOCAL
        } else {
            OpenIntent::PASSIVE
        }
    }

    /// Per-pane sizing and new-lease open intent for one visible tiled pane.
    ///
    /// When a locally owned pane's outer tile (`tile_grid`) is unchanged and
    /// only its inner `alloc` changed (for example, `stable_scrollbar_gutter`
    /// toggling 1 column on alt-screen entry/exit), the client still claims the
    /// resize without requiring an external `local_geometry` event — while a
    /// remote layout split or ratio change alters `tile_grid` and stays passive.
    pub(super) fn tiled_pane_intent(
        &mut self,
        id: &str,
        alloc: (u16, u16),
        tile_grid: (u16, u16),
        settling: bool,
        view: &View,
    ) -> (SizeIntent, OpenIntent) {
        if settling {
            return (SizeIntent::Passive, OpenIntent::PASSIVE);
        }
        let authorized = self.claim_next.remove(id);
        let gutter_change = self
            .owned
            .get(id)
            .is_some_and(|entry| entry.requested != alloc && entry.tile == Some(tile_grid));
        let claim = self.local_layout_geometry
            || authorized
            || gutter_change
            || (self.local_geometry && self.owned.contains_key(id));
        if claim {
            self.record_claimed_tile(id, alloc, tile_grid, view);
            (SizeIntent::Claim, OpenIntent::LOCAL)
        } else {
            if let Some(entry) = self.owned.get_mut(id)
                && entry.requested == alloc
                && entry.tile.is_none()
            {
                entry.tile = Some(tile_grid);
            }
            (SizeIntent::Passive, OpenIntent::PASSIVE)
        }
    }

    /// A confirmed creation whose terminal the inventory does not list yet.
    pub(super) fn awaits_creation(&self) -> bool {
        self.pending_effect
            .as_ref()
            .is_some_and(|effect| effect.focus.is_some())
    }

    /// Consumes geometry authorization after a settled draw pass once no
    /// creation focus is still waiting to land.
    pub(super) fn finish_geometry_pass(&mut self, settling: bool) {
        if !settling && !self.awaits_creation() {
            self.local_geometry = false;
            self.local_layout_geometry = false;
            self.bootstrapped = true;
        }
    }

    pub(super) fn owns(&self, terminal: &str) -> bool {
        self.owned.contains_key(terminal)
    }
}

impl App {
    /// Open intent for an active tiled pane switch.
    pub(super) fn active_open_intent(
        &mut self,
        target: Option<&str>,
        alloc: (u16, u16),
    ) -> OpenIntent {
        self.sizing
            .sync_ownership(&self.pane, &self.size_leases, &self.view);
        self.sizing
            .take_active_open_intent(target, alloc, &self.view)
    }
}
