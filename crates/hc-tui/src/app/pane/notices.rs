//! Core-specific connection/ownership facts for Source notice presentation.
use super::*;

pub(crate) struct PaneNotice {
    pub title: &'static str,
    pub body: String,
    pub take_control: bool,
}

impl Pane {
    // Derive this from the authoritative core grid and our current local
    // allocation. Comparing against `allocated` (rather than `registered_grid`)
    // surfaces mismatches even when local geometry updated passively, while
    // suppressing transient warnings while an authorized resize is queued.
    pub(super) fn has_size_mismatch(&self) -> bool {
        matches!(&self.state, State::Live(live)
            if live.spec.role == Role::Active
                && !live.resize_echoes.waiting()
                && !self.has_pending_resize()
                && live.core_grid != self.allocated)
    }

    /// Seeds the target's inventory grid right after a retarget. The
    /// attach reply can beat the next watcher publication, and without a
    /// baseline a stale inventory grid would then look like another viewer.
    /// A known grid stays: `on_view` must still see the next change.
    pub(crate) fn seed_inventory_grid(&mut self, view: &View) {
        if self.inventory_grid.is_none()
            && let Some(spec) = self.spec()
            && let Some(term) = view.inventory.get(&spec.terminal)
        {
            self.inventory_grid = Some((term.cols.max(1), term.rows.max(1)));
        }
    }

    /// Gives up on resize echoes past the backstop: `true` when that
    /// reveals a mismatch to draw.
    pub(super) fn settle_resize_notice(&mut self, now: Instant) -> bool {
        if let State::Live(live) = &mut self.state
            && live.resize_echoes.expire(now)
        {
            if live.core_grid != live.registered_grid {
                live.size_owned = false;
                if live.desired_focus == Some(true) {
                    live.desired_focus = None;
                }
            }
            return self.has_size_mismatch();
        }
        false
    }

    pub(crate) fn notice(&self) -> Option<PaneNotice> {
        let (title, body, take_control) = if let Some(error) = &self.close_error {
            ("Input drain failed", error.clone(), false)
        } else if let Some(dropped) = &self.dropped_drain {
            ("Input drain failed", dropped.clone(), false)
        } else {
            match &self.state {
                State::Live(live) if live.paint_gate.await_paint() => (
                    "Terminal loading",
                    "Waiting for terminal state before forwarding input".into(),
                    false,
                ),
                State::Live(live) if live.vt_broken.is_some() => (
                    "Terminal error",
                    live.vt_broken.clone().unwrap_or_default(),
                    false,
                ),
                State::Live(_) if self.has_size_mismatch() => (
                    "Terminal size",
                    "Terminal uses a different size. Type or click to take control.".into(),
                    true,
                ),
                State::Down { reason, .. } => ("Terminal disconnected", reason.clone(), false),
                State::Gone { reason, .. } => ("Terminal unavailable", reason.clone(), false),
                State::Opening { .. } if self.vt.is_some() => (
                    "Reconnecting",
                    "Waiting for a fresh terminal paint".into(),
                    false,
                ),
                _ => return None,
            }
        };
        Some(PaneNotice {
            title,
            body: crate::sidebar::clean(&body),
            take_control,
        })
    }

    /// An explicit user request bypasses resize coalescing for a previous claim.
    /// Ownership remains only a suspicion until the core reports our grid.
    pub(crate) fn take_control(&mut self) {
        if let State::Live(live) = &mut self.state {
            if live.spec.role != Role::Active {
                return;
            }
            live.size_owned = true;
            live.force_size_claim = true;
            live.desired_size = Some(self.allocated);
            if self.outer_focus == Some(true) && !live.positive_focus_sent {
                live.desired_focus = Some(true);
            }
            self.push_controls();
        }
    }
}
