//! Tiled pane allocation and silent size-lease reconciliation during draw.
use super::pane::SizeIntent;
use super::*;

impl App {
    /// Reconciles visible tiled pane allocations and `SizeLease` connections
    /// for one draw frame using the central sizing policy so remotely induced
    /// layout changes update allocations and open leases passively.
    pub(super) fn sync_tiled_geometry(&mut self, width: u16, height: u16) {
        // One shared geometry: the attach allocation IS the paintable
        // inner rect — no clipped last column, row or cursor.
        self.area = (width, height);
        let layout = self.shell.layout_config().layout(
            width,
            height,
            self.shell_state.sidebar_collapsed,
            pane_geometry::focused_tab_count(self),
            self.sidebar_width,
        );
        let infos = pane_geometry::pane_infos(self, layout.pane_surface);
        // Zoom covers the rest of the focused tab: the reference resizes
        // only the zoomed pane, so each covered pane's lease stays alive
        // at its last allocation instead of dropping to headless size.
        let covered = self
            .projection
            .snapshot
            .focused_tab_id
            .as_ref()
            .and_then(|id| self.projection.layouts.get(id))
            .filter(|tab| tab.zoomed.is_some())
            .and_then(|tab| tab.root.as_ref())
            .map(|root| {
                root.terminals()
                    .into_iter()
                    .filter(|id| !infos.iter().any(|info| &info.id == id))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        // A lease outlives its tab for as long as the pane stays in the observer
        // LRU: the program keeps its size while hidden, so coming back resizes
        // nothing. The LRU, not the observer map: on a switch the pane retargets
        // and this frame draws before `sync_observers` opens the observer for
        // the tab just left (the focused terminal drops its own once painted).
        self.size_leases.retain(|id, _| {
            !id.is_empty()
                && self.view.inventory.get(id).is_some()
                && (infos.iter().any(|info| &info.id == id)
                    || covered.contains(id)
                    || self.observers.contains_key(id)
                    || self.observer_mru.contains(id)
                    || self.pane.target() == Some(id.as_str())
                    || self.floats.values().any(|entry| &entry.terminal == id))
        });
        // While a layout write is in flight, inventory can publish a new
        // member before the CAS lands — a transient un-zoomed split that
        // must not resize panes the confirmed layout will cover. Geometry
        // still draws; size claims wait for the write to settle.
        let settling = self.pending_actions > 0;
        self.sizing
            .sync_ownership(&self.pane, &self.size_leases, &self.view);
        for info in infos {
            let tile_inner = crate::chrome::panes::pane_inner_rect(info.rect, info.borders);
            let inner = self
                .displayed_pane(&info.id)
                .map(|pane| pane_geometry::inner_for(pane, &info, self.shell.pane_scrollbars).0)
                .unwrap_or(tile_inner);
            let (cols, rows) = (inner.width.max(1), inner.height.max(1));
            let tile_grid = (tile_inner.width.max(1), tile_inner.height.max(1));
            let (alloc_intent, lease_open_intent) = self.sizing.tiled_pane_intent(
                &info.id,
                (cols, rows),
                tile_grid,
                settling,
                &self.view,
            );
            if info.is_focused && !settling {
                self.pane.allocate(cols, rows, alloc_intent);
            }
            if !settling && let Some(pane) = self.observers.get_mut(&info.id) {
                pane.allocate(cols, rows, SizeIntent::Passive);
            }
            if info.id.is_empty() || self.view.inventory.get(&info.id).is_none() {
                continue;
            }
            // A new lease takes its size from this layout, which isn't final
            // while a write is in flight. Opened now, it would attach at the
            // default size and, as the newest typing viewer, resize the program.
            if settling && !self.size_leases.contains_key(&info.id) {
                continue;
            }
            if !self.size_leases.contains_key(&info.id) {
                let mut lease = self.new_pane();
                lease.allocate(cols, rows, SizeIntent::Passive);
                lease.want_with_intent(
                    Some(Spec {
                        terminal: info.id.clone(),
                        role: Role::SizeLease,
                    }),
                    lease_open_intent,
                );
                self.size_leases.insert(info.id.clone(), lease);
            }
            if !settling && let Some(lease) = self.size_leases.get_mut(&info.id) {
                lease.allocate(cols, rows, alloc_intent);
            }
        }
        self.sizing.finish_geometry_pass(settling);
        self.sync_popup_geometry();
        for lease in self.size_leases.values_mut() {
            lease.on_view(&self.view);
        }
    }
}
