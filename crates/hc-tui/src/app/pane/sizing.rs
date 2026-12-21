//! Pane allocation, registered-grid tracking, and host-focus control.
use super::*;

impl Pane {
    /// Records the pane's allocated inner area using the default claiming
    /// intent (deliberate local geometry change).
    pub fn allocated(&mut self, cols: u16, rows: u16) {
        self.allocate(cols, rows, SizeIntent::Claim);
    }

    /// Updates the pane's allocated inner area with an explicit sizing intent.
    ///
    /// - Seeding an `Idle` pane records the geometry for the next attach
    ///   without setting disconnected resize flags.
    /// - A `SizeIntent::Passive` update records local geometry without
    ///   sending `RESIZE` or setting `allocation_changed_disconnected`,
    ///   leaving `registered_grid` at the last size acknowledged by the core.
    /// - A `SizeIntent::Claim` update queues a `RESIZE` on live `Active` /
    ///   `SizeLease` wires and remembers disconnected changes while `Opening`,
    ///   `Down`, or `Gone`.
    pub(crate) fn allocate(&mut self, cols: u16, rows: u16, intent: SizeIntent) {
        let changed = self.allocated != (cols, rows);
        self.allocated = (cols, rows);
        match &mut self.state {
            State::Idle => {}
            State::Opening { .. } | State::Down { .. } | State::Gone { .. } => {
                if changed && intent == SizeIntent::Claim {
                    self.allocation_changed_disconnected = true;
                }
            }
            State::Live(live) => {
                if live.spec.role == Role::Observe || intent == SizeIntent::Passive {
                    return;
                }
                if changed || live.registered_grid != (cols, rows) {
                    live.desired_size = Some((cols, rows));
                    self.push_controls();
                }
            }
        }
    }

    /// The last layout allocation reported to this pane.
    pub(crate) fn allocated_size(&self) -> (u16, u16) {
        self.allocated
    }

    /// Whether an authorized resize is queued locally and has not yet reached
    /// the writer task.
    pub(super) fn has_pending_resize(&self) -> bool {
        let desired = matches!(&self.state, State::Live(live) if live.desired_size.is_some());
        desired
            || self
                .pending
                .iter()
                .any(|item| matches!(item, Pending::Control(Out::Resize(..))))
    }

    /// Outer-terminal focus changed — a real event, never synthetic.
    /// Only the focused (active) attach reports it; observers can't.
    pub fn focused(&mut self, focused: bool) {
        self.outer_focus = Some(focused);
        if matches!(
            self.state,
            State::Opening { .. } | State::Down { .. } | State::Gone { .. }
        ) {
            self.focus_changed_disconnected = true;
        }
        if let State::Live(live) = &mut self.state
            && live.spec.role == Role::Active
        {
            live.desired_focus = Some(focused);
            self.push_controls();
        }
    }
}
