// Derived from herdr src/client/shell/mouse.rs (Apache-2.0).
//! Content gestures stay with their original attach generation through release.
use hc_vt::{Mods, MouseAction, MousePosition};

use super::App;
use super::input::{MouseButton, MouseEventKind, MouseInput};
use crate::chrome::render::PaneHit;

/// Result of routing a host mouse event: whether chrome should ignore it,
/// whether it was forwarded without changing any visible client state, or
/// whether client state changed and needs a redraw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MouseOutcome {
    Unhandled,
    Forwarded,
    Changed,
}

#[cfg(test)]
impl MouseOutcome {
    pub(crate) fn is_handled(self) -> bool {
        self != Self::Unhandled
    }
}

impl App {
    pub(super) fn sync_pixel_mouse(&mut self) {
        let child_capture = self.pane.vt().is_some_and(|vt| vt.mouse_tracking());
        let enabled = self.shell.mouse_capture || child_capture;
        let desired = self.host_sgr_pixel_mouse == Some(true)
            && self.host_facts.cell_px.is_some()
            && enabled
            && self
                .pane
                .vt()
                .is_some_and(|vt| vt.mode(1016).unwrap_or(false));
        if (desired != self.host_pixel_mouse_active || enabled != self.host_mouse_capture_active)
            && let Ok(sequence) = crate::terminal_modes::mouse_capture_sequence(enabled, desired)
            && (self.host_control)(&sequence).is_ok()
        {
            self.host_pixel_mouse_active = desired;
            self.host_mouse_capture_active = enabled;
        }
    }

    pub(super) fn on_host_mouse(&mut self, mut mouse: MouseInput) -> MouseOutcome {
        self.host_mouse_pixels = None;
        if let Some((x, y)) = mouse.sgr_position {
            if self.host_pixel_mouse_active {
                let geometry = crate::mouse_geometry::HostGeometry::current().or_else(|| {
                    let (cw, ch) = self.host_facts.cell_px?;
                    crate::mouse_geometry::HostGeometry::new(
                        self.area.0,
                        self.area.1,
                        u32::from(self.area.0) * cw,
                        u32::from(self.area.1) * ch,
                    )
                });
                let Some(geometry) = geometry else {
                    return MouseOutcome::Unhandled;
                };
                let Some((column, row)) = geometry.cell(x, y) else {
                    return MouseOutcome::Unhandled;
                };
                mouse.col = column;
                mouse.row = row;
                self.host_mouse_pixels = Some(crate::mouse_geometry::HostPixels { x, y, geometry });
            } else if x > u32::from(u16::MAX) + 1 || y > u32::from(u16::MAX) + 1 {
                return MouseOutcome::Unhandled;
            }
        }
        let outcome = self.on_mouse(mouse);
        self.host_mouse_pixels = None;
        outcome
    }

    /// Routes a mouse event to a pane before chrome routing.
    /// `Forwarded` means the event was handled without changing any visible
    /// client state (so no redraw is needed until child output arrives).
    /// Forwards a mouse event to the active pane. Returns `true` only if
    /// visible client state changed (scrolled-back viewport jumped to bottom,
    /// backlog badge changed, or input was rejected).
    pub(super) fn send_pane_mouse(&mut self, hit: &PaneHit, mouse: MouseInput) -> bool {
        // The source gates pane input on hit.mouse_reporting alone — shell
        // modes (Navigate, Resize) only reroute keyboard input.
        // Source replays an unclaimed Ctrl-click after link activation without
        // its raw pixel metadata; the press therefore uses the cell center.
        let fallback_click = self.shell.mouse_capture
            && mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && mouse.mods.contains(Mods::CTRL);
        let pixels = self.host_mouse_pixels.filter(|_| !fallback_click);
        let mut input = native_input(hit, mouse);
        if let Some(vt) = self.displayed_pane(&hit.pane_id).and_then(|p| p.vt_ref())
            && vt.mode(1016).unwrap_or(false)
        {
            let (cw, ch) = vt.cell_px();
            if let Some(crate::mouse_geometry::Position::Pixels { x, y }) = pixels.and_then(|p| {
                p.pane_position(
                    hit.inner_rect,
                    u32::from(hit.inner_rect.width) * cw,
                    u32::from(hit.inner_rect.height) * ch,
                )
            }) {
                input.position = MousePosition::Pixels { x, y };
            }
        }
        let mut changed = false;
        if self.pane.target() == Some(hit.pane_id.as_str()) {
            if mouse.kind != MouseEventKind::Moved {
                changed |= self.reset_displayed_scroll();
                if self
                    .focused
                    .as_deref()
                    .and_then(|id| self.displayed_pane(id))
                    .is_none_or(|pane| !std::ptr::eq(pane, &self.pane))
                {
                    changed |= self.pane.reset_scroll();
                }
            }
            let before_backlog = self.pane.input_backlog();
            let before_notice = self.pane.notice().is_some();
            let accepted = self.pane.mouse(input);
            let after_backlog = self.pane.input_backlog();
            let after_notice = self.pane.notice().is_some();
            changed |=
                !accepted || before_backlog != after_backlog || before_notice != after_notice;
        }
        changed
    }

    pub(super) fn open_resolved_url(&mut self, url: &str) {
        if let Err(error) = (self.open_url)(url) {
            self.show_notice("Open link failed", &error);
        }
    }
}

pub(super) fn is_link_activation_press(mouse: MouseInput) -> bool {
    mouse.kind == MouseEventKind::Down(MouseButton::Left)
        && (mouse.mods == Mods::CTRL || mouse.mods == Mods::SUPER)
}

pub(super) fn is_local_selection_press(mouse: MouseInput) -> bool {
    mouse.kind == MouseEventKind::Down(MouseButton::Left) && mouse.mods.is_empty()
}

pub(super) fn is_shift_selection_press(mouse: MouseInput) -> bool {
    mouse.kind == MouseEventKind::Down(MouseButton::Left) && mouse.mods == Mods::SHIFT
}

pub(super) fn is_shift_scroll(mouse: MouseInput) -> bool {
    matches!(
        mouse.kind,
        MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
    ) && mouse.mods == Mods::SHIFT
}

pub(super) fn native_input(hit: &PaneHit, mouse: MouseInput) -> hc_vt::MouseInput {
    use hc_vt::MouseButton as B;
    let button = |b| match b {
        MouseButton::Left => B::Left,
        MouseButton::Middle => B::Middle,
        MouseButton::Right => B::Right,
    };
    let (action, button) = match mouse.kind {
        MouseEventKind::Down(b) => (MouseAction::Press, Some(button(b))),
        MouseEventKind::Up(b) => (MouseAction::Release, Some(button(b))),
        MouseEventKind::Drag(b) => (MouseAction::Motion, Some(button(b))),
        MouseEventKind::Moved => (MouseAction::Motion, None),
        MouseEventKind::ScrollUp => (MouseAction::Press, Some(B::WheelUp)),
        MouseEventKind::ScrollDown => (MouseAction::Press, Some(B::WheelDown)),
        MouseEventKind::ScrollLeft => (MouseAction::Press, Some(B::WheelLeft)),
        MouseEventKind::ScrollRight => (MouseAction::Press, Some(B::WheelRight)),
    };
    hc_vt::MouseInput {
        action,
        button,
        mods: mouse.mods,
        position: MousePosition::Cell {
            column: mouse.col.saturating_sub(hit.inner_rect.x),
            row: mouse.row.saturating_sub(hit.inner_rect.y),
        },
    }
}

#[cfg(test)]
#[path = "pane_mouse_tests.rs"]
mod tests;
