//! Per-client focus reconciliation, zoom visibility, and pending local effects.
use super::*;

impl App {
    /// Applies a confirmed local layout mutation's focus/close/geometry effect
    /// before shared-document consumption runs. Keeps the effect armed while a
    /// newly created terminal has not yet appeared in inventory.
    pub(super) fn apply_pending_local_effect(&mut self) {
        if self.pending_actions > 0 {
            return;
        }
        let current_core = self
            .view
            .core
            .as_ref()
            .map(|c| c.id.as_str())
            .unwrap_or_default();
        let Some(effect) = self.sizing.pending_effect.clone() else {
            return;
        };
        if effect.core != current_core {
            self.sizing.pending_effect = None;
            return;
        }
        if effect.geometry_changed {
            self.sizing.authorize_local_layout_geometry();
        }
        if let Some(target) = &effect.focus {
            if self.terminal_focusable(target) {
                if self.focused.as_deref() != Some(target.as_str()) {
                    self.focused = Some(target.clone());
                }
                if effect.claim_focus {
                    self.sizing.authorize_claim_terminal(target);
                }
                self.sizing.authorize_local_focus();
                self.sizing.pending_effect = None;
            }
            return;
        }
        if !effect.closed.is_empty() {
            let focused_closed = self
                .focused
                .as_ref()
                .is_some_and(|id| effect.closed.contains(id));
            if (focused_closed || self.focus_missing())
                && let Some(next) = &effect.close_next
                && self.terminal_focusable(next)
            {
                self.focused = Some(next.clone());
                self.sizing.authorize_local_focus();
            }
        }
        self.sizing.pending_effect = None;
    }

    /// Whether `terminal` is present in inventory and not tombstoned by the
    /// owned layout document.
    fn terminal_focusable(&mut self, terminal: &str) -> bool {
        let Some(record) = self.view.inventory.get(terminal) else {
            return false;
        };
        let own = self.project_cache.own_document(&self.view);
        own.closed.get(terminal) != Some(&record.created_ms)
    }

    /// Restores the last shared `document.focus` once during initial startup
    /// when this client has no focused pane yet. Once focused, each client
    /// keeps its own independent focus while still synchronizing shared
    /// workspace, tab, split, order, and zoom structure.
    pub(super) fn follow_shared_focus(&mut self) {
        if self.pending_actions > 0 {
            return;
        }
        let key = hc_proto::watch::DocKey {
            machine: None,
            name: "hc-tui".into(),
        };
        let Some(stored) = self.view.documents.get(&key).filter(|d| d.error.is_none()) else {
            return;
        };
        let stamp = (
            self.view
                .core
                .as_ref()
                .map(|c| c.id.clone())
                .unwrap_or_default(),
            stored.version,
        );
        if self.layout_seen.as_ref() == Some(&stamp) {
            return;
        }
        if let Ok(document) = crate::structure::Document::decode_ref(&stored.value) {
            if self.focused.is_some() {
                self.layout_seen = Some(stamp);
                return;
            }
            if let Some(focus) = document.focus {
                if self.view.inventory.get(&focus).is_none() {
                    return;
                }
                self.sizing.mark_passive_focus();
                self.sizing.mark_bootstrapped();
                self.focused = Some(focus);
            }
            self.layout_seen = Some(stamp);
        }
    }
}

#[cfg(test)]
#[path = "shared_focus_tests.rs"]
mod tests;
