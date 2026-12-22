//! Persistent observers retain appearance. A pane that has been visible also
//! holds a silent size lease for as long as its observer stays cached.
//! The focused pane keeps
//! its existing original-wire input leases, including across focus changes.
use super::*;
use hc_proto::client::Output;

/// The current tab is pinned; retain at most this many off-tab VTs. Every
/// cached VT wire is observe-only. Scrollback remains bounded per Pane.
pub(super) const RECENT_PANES: usize = 64;

/// An event routed to a pane the frame can show. A `RouteClosed`
/// without error retires a drained wire — bookkeeping only — and a
/// `WriterProgress` retry is invisible unless the input backlog badge
/// or the pane notice moved. Everything else can repaint.
fn visible_pane_event(pane: &mut pane::Pane, event: PaneEv, now: Instant) -> bool {
    match &event {
        PaneEv::RouteClosed { error: None, .. } => {
            pane.on_event(event, now);
            false
        }
        PaneEv::WriterProgress { .. } => {
            let before = (pane.input_backlog(), pane.notice().is_some());
            pane.on_event(event, now);
            (pane.input_backlog(), pane.notice().is_some()) != before
        }
        PaneEv::Out {
            out: Output::Data(_),
            ..
        } => {
            let before = (
                pane.is_painted(),
                pane.vt_ref().map(hc_vt::Vt::id),
                pane.notice().is_some(),
                pane.has_vt_error(),
            );
            let applied = pane.on_event_applied(event, now);
            let after = (
                pane.is_painted(),
                pane.vt_ref().map(hc_vt::Vt::id),
                pane.notice().is_some(),
                pane.has_vt_error(),
            );
            applied || before != after
        }
        _ => {
            pane.on_event(event, now);
            true
        }
    }
}

impl App {
    pub(super) async fn shutdown_panes(&mut self) {
        let mut closing = tokio::task::JoinSet::new();
        for mut pane in std::mem::take(&mut self.observers)
            .into_values()
            .chain(std::mem::take(&mut self.size_leases).into_values())
        {
            closing.spawn(async move {
                pane.shutdown().await;
                pane.close_failure().map(str::to_owned)
            });
        }
        if let Some(mut popup) = self.popup.take() {
            closing.spawn(async move {
                popup.pane.shutdown().await;
                popup.pane.close_failure().map(str::to_owned)
            });
        }
        if let Some(mut peek) = self.peek.take() {
            closing.spawn(async move {
                peek.pane.shutdown().await;
                peek.pane.close_failure().map(str::to_owned)
            });
        }
        self.pane.shutdown().await;
        while let Some(result) = closing.join_next().await {
            if let Ok(Some(error)) = result {
                self.background_failure.get_or_insert(error);
            }
        }
    }

    pub(super) fn reset_displayed_scroll(&mut self) -> bool {
        let Some(id) = self.focused.clone() else {
            return false;
        };
        let Some(vt) = self.displayed_pane_mut(&id).and_then(|p| p.vt()) else {
            return false;
        };
        let before = vt.scrollbar();
        vt.scroll_to_bottom();
        vt.scrollbar() != before
    }

    /// A pane-bound page key pages the *displayed* pane's scrollback —
    /// the reference applies its PageKey rule to whatever the pane
    /// shows, so the scroll must land on the same surface
    /// `reset_displayed_scroll` and wheel scrolling use: a
    /// fresh-painted observer can hold the screen during reattach.
    /// `true` once scrolled: the key is UI-consumed and never forwards.
    pub(super) fn pane_page_scroll(&mut self, key: &input::TerminalKey) -> bool {
        let Some(id) = self.pane.target().map(str::to_owned) else {
            return false;
        };
        self.displayed_pane_mut(&id)
            .is_some_and(|pane| pane.page_scroll(key))
    }
    pub(super) fn visible_panes(&self) -> Vec<String> {
        let Some(tab) = self
            .projection
            .snapshot
            .focused_tab_id
            .as_ref()
            .and_then(|id| self.projection.layouts.get(id))
        else {
            return self.focused.iter().cloned().collect();
        };
        if let Some(zoomed) = &tab.zoomed {
            return vec![zoomed.clone()];
        }
        tab.root.as_ref().map(|r| r.terminals()).unwrap_or_default()
    }

    pub(super) fn sync_observers(&mut self) {
        let current = self
            .projection
            .snapshot
            .focused_tab_id
            .as_ref()
            .and_then(|id| self.projection.layouts.get(id))
            .and_then(|t| t.root.as_ref())
            .map(|root| root.terminals())
            .unwrap_or_else(|| self.focused.iter().cloned().collect());
        self.observer_mru
            .retain(|id| self.view.inventory.get(id).is_some());
        for id in &current {
            self.observer_mru.retain(|old| old != id);
            self.observer_mru.push_back(id.clone());
        }
        let keep = self
            .observer_mru
            .iter()
            .rev()
            .filter(|id| !current.contains(id))
            .take(RECENT_PANES)
            .cloned()
            .chain(current.iter().cloned())
            .collect::<std::collections::HashSet<_>>();
        self.observer_mru.retain(|id| keep.contains(id));
        // The focused terminal paints through its own active attach — a
        // duplicate observer would feed a second VT for nothing. One
        // opened before the focus moved stays only until the active
        // wire finishes its first paint, so a switch never flashes a
        // blank pane; a new one for the focused terminal never opens.
        let focused_ready = self.pane.has_fresh_paint();
        let active_target = self.pane.target();
        self.observers.retain(|id, _| {
            keep.contains(id) && (active_target != Some(id.as_str()) || !focused_ready)
        });
        for id in keep {
            if active_target == Some(id.as_str()) && !self.observers.contains_key(&id) {
                continue;
            }
            if !self.observers.contains_key(&id) {
                let mut pane = self.new_tiled_pane();
                pane.want(Some(Spec {
                    terminal: id.clone(),
                    role: Role::Observe,
                }));
                self.observers.insert(id.clone(), pane);
            }
            if let Some(pane) = self.observers.get_mut(&id) {
                pane.on_view(&self.view);
            }
        }
        // Off-tab observers pace their DATA onto the shared flush grid;
        // visible ones are rendered surfaces and stay live.
        let visible = self.visible_panes();
        for (id, pane) in &mut self.observers {
            pane.set_off_tab(!visible.iter().any(|v| v == id));
        }
    }

    /// The active wire's first paint replaces a cached observer's screen.
    /// While the switch is in flight that observer stays live and keeps
    /// feeding the VT, so nothing printed between the switch and this
    /// paint is lost; the paint then lands in that VT instead of a fresh
    /// one replaying history. Adopting and dropping the observer in the
    /// same step is what makes the handover atomic.
    fn adopt_cached_screen(&mut self, event: &PaneEv) {
        let PaneEv::Out {
            generation,
            out: Output::Data(_),
        } = event
        else {
            return;
        };
        if *generation != self.pane.generation() || !self.pane.awaits_warm_paint() {
            return;
        }
        let Some(id) = self.pane.target().map(str::to_owned) else {
            return;
        };
        // The promise is kept only by the incarnation it was made for.
        // Anything else is left to the pane's own cold reopen, which
        // still asks for full history.
        let current = self.pane.incarnation();
        let usable = self
            .observers
            .get(&id)
            .and_then(|observer| observer.warm_ticket())
            .is_some_and(|warm| Some(warm.incarnation) == current);
        if !usable {
            return;
        }
        if let Some(retained) = self.observers.get_mut(&id).and_then(pane::Pane::take_warm) {
            self.pane.adopt_warm(retained);
            self.observers.remove(&id);
        }
    }

    /// Route an attach-actor report to its owning pane; `true` only
    /// when the event can change what the frame paints. Off-tab
    /// observers and size leases update retained state silently —
    /// their bells and clipboard writes surface through the drains.
    pub(super) fn pane_event(&mut self, event: PaneEv, now: Instant) -> bool {
        let route = event.route();
        if self.pane.owns_route(route) {
            self.adopt_cached_screen(&event);
            let dirty = visible_pane_event(&mut self.pane, event, now);
            // The focused wire's fresh paint retires the stale observer
            // kept warm for the switch — close it now instead of
            // waiting for the next view publish.
            if self.pane.has_fresh_paint()
                && let Some(id) = self.pane.target()
            {
                self.observers.remove(id);
            }
            return dirty;
        }
        if let Some(popup) = self
            .popup
            .as_mut()
            .filter(|popup| popup.pane.owns_route(route))
        {
            return visible_pane_event(&mut popup.pane, event, now);
        }
        if let Some(peek) = self
            .peek
            .as_mut()
            .filter(|peek| peek.pane.owns_route(route))
        {
            return visible_pane_event(&mut peek.pane, event, now);
        }
        // Size leases never paint; check them before pricing out the
        // visible set an observer event might need.
        if let Some(pane) = self
            .size_leases
            .values_mut()
            .find(|pane| pane.owns_route(route))
        {
            pane.on_event(event, now);
            return false;
        }
        let visible = self.visible_panes();
        if let Some((id, pane)) = self
            .observers
            .iter_mut()
            .find(|(_, pane)| pane.owns_route(route))
        {
            if visible.iter().any(|pane_id| pane_id == id) {
                return visible_pane_event(pane, event, now);
            }
            pane.on_event(event, now);
        }
        false
    }

    pub(super) fn pane_wake(&self) -> Option<Instant> {
        self.pane
            .next_wake()
            .into_iter()
            .chain(self.popup.iter().filter_map(|p| p.pane.next_wake()))
            .chain(self.peek.iter().filter_map(|p| p.pane.next_wake()))
            .chain(
                self.observers
                    .values()
                    .chain(self.size_leases.values())
                    .filter_map(|p| p.next_wake()),
            )
            .min()
    }

    /// `true` when a due retry moved an on-screen pane — the new
    /// attach state paints next.
    pub(super) fn pane_retry(&mut self, now: Instant) -> bool {
        let mut dirty = self.pane.fire_retry(now);
        if let Some(popup) = self.popup.as_mut() {
            dirty |= popup.pane.fire_retry(now);
        }
        if let Some(peek) = self.peek.as_mut() {
            dirty |= peek.pane.fire_retry(now);
        }
        let visible = self.visible_panes();
        for (id, pane) in self.observers.iter_mut() {
            if visible.iter().any(|pane_id| pane_id == id) {
                dirty |= pane.fire_retry(now);
            } else {
                pane.fire_retry(now);
            }
        }
        for pane in self.size_leases.values_mut() {
            pane.fire_retry(now);
        }
        dirty
    }

    /// The pane whose screen to draw: whichever has a complete paint —
    /// the focused wire wins a tie since its stream is the one input
    /// sees. While neither has one, a retained observer screen beats an
    /// attach with nothing to show, so a switch or resize never
    /// flashes an empty pane. A shown floating terminal is included by
    /// its own id so popup scrolling/selection can use the same VT
    /// machinery; popup ids never collide with layout panes.
    pub(super) fn displayed_pane(&self, id: &str) -> Option<&pane::Pane> {
        if let Some(popup) = self.popup.as_ref().filter(|popup| popup.terminal == id) {
            return Some(&popup.pane);
        }
        let observer = self.observers.get(id);
        let active = (self.pane.target() == Some(id)).then_some(&self.pane);
        active
            .filter(|p| p.has_fresh_paint())
            .or_else(|| observer.filter(|p| p.has_fresh_paint()))
            .or_else(|| observer.filter(|p| p.vt_ref().is_some()))
            .or_else(|| active.filter(|p| p.vt_ref().is_some()))
            .or(active)
            .or(observer)
    }

    pub(super) fn displayed_pane_mut(&mut self, id: &str) -> Option<&mut pane::Pane> {
        if self
            .popup
            .as_ref()
            .is_some_and(|popup| popup.terminal == id)
        {
            return self.popup.as_mut().map(|popup| &mut popup.pane);
        }
        if self
            .displayed_pane(id)
            .is_some_and(|p| std::ptr::eq(p, &self.pane))
        {
            Some(&mut self.pane)
        } else {
            self.observers.get_mut(id)
        }
    }
}

#[cfg(test)]
#[path = "multipane_tests.rs"]
mod tests;
