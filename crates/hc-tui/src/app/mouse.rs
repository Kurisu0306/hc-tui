// Derived from herdr src/client/shell/mouse.rs (Apache-2.0).
//! Mouse routing over the last frame's `ShellHitMap`, in the
//! reference's press order: sidebar toggle → dividers → scrollbars →
//! sort toggle → machine rows → tab arrows → group toggles → workspace
//! press → tab press → agent rows → panes. Scroll wheels move the
//! workspace/agent lists by the configured `mouse_scroll_lines`…
//! reference scrolls by 1 regardless of the setting for the lists; the
//! config lines only apply to pane scroll.
//!
//! Input has one focused connection: a "focus" resolves to the attached
//! terminal behind a workspace/tab/agent hit, and pane wheel scroll is
//! the VT's own viewport scroll (`scroll_delta`) — or SGR bytes to the
//! program when it enabled mouse tracking.

use ratatui::layout::{Position, Rect};
use std::time::Instant;

use crate::chrome::scroll;

use super::input::{MouseButton, MouseEventKind, MouseInput};
use super::pane_mouse::MouseOutcome;
use super::{App, Mode};

/// The reference's `super::contains`.
pub(super) fn contains(rect: Rect, point: (u16, u16)) -> bool {
    rect.contains(Position {
        x: point.0,
        y: point.1,
    })
}

/// What a left-press grabbed — the reference's `ClientChromeDrag`
/// subset hc-tui implements.
#[derive(Clone)]
pub(crate) enum ChromeDrag {
    PaneSplit {
        hit: Box<super::layout_mouse::SplitHit>,
        edit: Box<crate::operations::Edit>,
        grab: i32,
        last: Option<Instant>,
        core: String,
    },
    SidebarWidth,
    SidebarSection,
    WorkspaceScrollbar {
        grab_row_offset: u16,
    },
    AgentScrollbar {
        grab_row_offset: u16,
    },
    PaneScrollbar {
        pane_id: String,
        grab_row_offset: Option<u16>,
    },
    NavigatorScrollbar {
        grab_row_offset: u16,
    },
}

/// A workspace row press pending release-or-drag — the reference
/// `ClientWorkspacePress`.
#[derive(Debug, Clone)]
pub(crate) struct WorkspacePress {
    pub endpoint_id: crate::chrome::snapshot::ClientEndpointId,
    pub workspace_id: String,
    pub start_column: u16,
    pub start_row: u16,
}

#[derive(Debug, Clone)]
pub(crate) struct TabPress {
    pub tab_id: String,
    pub start_column: u16,
    pub start_row: u16,
}

/// Double-click window for the sidebar-divider reset.
const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(350);
/// Press must move this far to become a workspace/tab drag (drag
/// reorder is deferred; the threshold still gates the release-click).
pub(crate) const DRAG_THRESHOLD: u16 = 2;

#[path = "mouse_drag.rs"]
mod drag;

#[path = "mouse_press.rs"]
mod press;

impl App {
    /// `layout.mobile`: under `mobile_width_threshold` the shell hides
    /// the sidebar and the switcher is the Navigate surface.
    fn mobile(&self) -> bool {
        self.area.0 <= self.shell.mobile_width_threshold
    }

    pub(crate) fn on_mouse(&mut self, mouse: MouseInput) -> MouseOutcome {
        if self.file_preview.is_some() {
            let changed = mouse.kind != MouseEventKind::Moved;
            if changed {
                self.handle_file_preview_mouse(mouse);
                self.sched.mark_dirty(Instant::now());
                return MouseOutcome::Changed;
            }
            return MouseOutcome::Forwarded;
        }
        if self.popup_mouse(&mouse) {
            self.sched.mark_dirty(Instant::now());
            return MouseOutcome::Changed;
        }
        if self.peek_mouse(&mouse) {
            self.sched.mark_dirty(Instant::now());
            return MouseOutcome::Changed;
        }
        if self.pane_mouse_gesture.is_some() {
            match self.route_pane_mouse(mouse) {
                MouseOutcome::Unhandled => {}
                MouseOutcome::Forwarded => return MouseOutcome::Forwarded,
                MouseOutcome::Changed => {
                    self.sched.mark_dirty(Instant::now());
                    return MouseOutcome::Changed;
                }
            }
        }
        // A chrome grab owns drag and release even when the pointer moves
        // into a different pane's content or outside its original track.
        if self.chrome_drag.is_some() {
            match mouse.kind {
                MouseEventKind::Drag(MouseButton::Left) => self.mouse_drag((mouse.col, mouse.row)),
                MouseEventKind::Up(MouseButton::Left) => self.mouse_release((mouse.col, mouse.row)),
                _ => {}
            }
            if matches!(
                mouse.kind,
                MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left)
            ) {
                self.sched.mark_dirty(Instant::now());
                return MouseOutcome::Changed;
            }
        }
        if self.dialog.is_some() {
            self.dialog_mouse(mouse);
            return MouseOutcome::Changed;
        }
        if self.worktree.is_some() {
            self.worktree_mouse(mouse);
            self.sched.mark_dirty(Instant::now());
            return MouseOutcome::Changed;
        }
        // The global command menu and the context menu overlay everything
        // but a dialog; each owns move highlight and press activation until
        // it closes.
        if self.global_menu.is_some() {
            self.global_menu_mouse(mouse);
            self.sched.mark_dirty(Instant::now());
            return MouseOutcome::Changed;
        }
        if self.machines.is_some() {
            self.machines_mouse(mouse);
            self.sched.mark_dirty(Instant::now());
            return MouseOutcome::Changed;
        }
        if self.menu.is_some() {
            self.menu_mouse(mouse);
            self.sched.mark_dirty(Instant::now());
            return MouseOutcome::Changed;
        }
        if self.help {
            self.handle_help_mouse(mouse);
            self.sched.mark_dirty(Instant::now());
            return MouseOutcome::Changed;
        }
        // The navigator overlay owns every mouse event while open —
        // `mouse.rs`'s Navigator branch routes row/search/scrollbar
        // hits, outside dismissal and the wheel before any chrome hit.
        if self.navigator.is_some() {
            self.handle_navigator_mouse(mouse);
            self.sched.mark_dirty(Instant::now());
            return MouseOutcome::Changed;
        }
        // The Settings overlay owns its popup: tab/choice/button hits,
        // outside-press cancel — the reference's Settings mouse branch.
        if self.update_modal.is_some() {
            self.handle_update_mouse(mouse);
            return MouseOutcome::Changed;
        }
        if self.settings.is_some() {
            self.handle_settings_mouse(mouse);
            self.sched.mark_dirty(Instant::now());
            return MouseOutcome::Changed;
        }
        if contains(self.take_control_hit, (mouse.col, mouse.row)) {
            if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                self.pane.take_control();
                self.sched.mark_dirty(Instant::now());
                return MouseOutcome::Changed;
            }
            return MouseOutcome::Unhandled;
        }
        // The toast's `notification_toast` hit — a click is `prefix+o`.
        if contains(self.notification_hit, (mouse.col, mouse.row)) {
            if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                self.focus_visible_notification();
                self.sched.mark_dirty(Instant::now());
                return MouseOutcome::Changed;
            }
            return MouseOutcome::Unhandled;
        }
        // The mobile switcher consumes every event in Navigate mode —
        // `mobile.rs` routes scroll/close/targets and eats the rest.
        if self.mobile() && self.mode == Mode::Navigate {
            self.mobile_navigate_mouse(mouse);
            self.sched.mark_dirty(std::time::Instant::now());
            return MouseOutcome::Changed;
        }
        if self.tab_press.is_some()
            && matches!(
                mouse.kind,
                MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left)
            )
        {
            match mouse.kind {
                MouseEventKind::Drag(_) => self.mouse_drag((mouse.col, mouse.row)),
                _ => self.mouse_release((mouse.col, mouse.row)),
            }
            self.sched.mark_dirty(Instant::now());
            return MouseOutcome::Changed;
        }
        // Down(Left) prologue: every left press reaching the main
        // dispatch retires the selection family first — the reference's
        // `Down(Left)` arm before any hit routing.
        let previous_pane_click = if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
            self.clear_selection_for_press()
        } else {
            None
        };
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && self.grab_split((mouse.col, mouse.row))
        {
            return MouseOutcome::Changed;
        }
        // An in-progress selection owns the pointer wherever it roams:
        // drags extend (clamped, edge-autoscrolling), releases finish and
        // copy, and the wheel scrolls the selection's own pane — none of
        // it reaches the pane under the cursor or chrome routing.
        if mouse.kind == MouseEventKind::Drag(MouseButton::Left)
            && let Some(hit) = self.active_selection_pane()
        {
            self.update_selection_drag(&hit, mouse.col, mouse.row);
            self.sched.mark_dirty(Instant::now());
            return MouseOutcome::Changed;
        }
        if mouse.kind == MouseEventKind::Up(MouseButton::Left) && self.word_selection.is_some() {
            self.finish_word_selection();
            self.sched.mark_dirty(Instant::now());
            return MouseOutcome::Changed;
        }
        if mouse.kind == MouseEventKind::Up(MouseButton::Left) && self.selection.is_some() {
            self.finish_selection();
            self.sched.mark_dirty(Instant::now());
            return MouseOutcome::Changed;
        }
        if self.scroll_in_progress_selection(mouse) {
            self.sched.mark_dirty(Instant::now());
            return MouseOutcome::Changed;
        }
        // Suppress any-event `1003` motion while an in-progress local selection
        // owns the pointer (hover resumes once the selection finishes).
        if mouse.kind == MouseEventKind::Moved && self.active_selection_pane().is_some() {
            return MouseOutcome::Forwarded;
        }
        let hover_changed = if mouse.kind == MouseEventKind::Moved {
            self.update_link_hover(mouse)
        } else {
            false
        };
        match self.route_pane_mouse(mouse) {
            MouseOutcome::Unhandled => {
                if hover_changed {
                    self.sched.mark_dirty(Instant::now());
                    return MouseOutcome::Changed;
                }
            }
            MouseOutcome::Forwarded => {
                if hover_changed {
                    self.sched.mark_dirty(Instant::now());
                    return MouseOutcome::Changed;
                }
                return MouseOutcome::Forwarded;
            }
            MouseOutcome::Changed => {
                self.sched.mark_dirty(Instant::now());
                return MouseOutcome::Changed;
            }
        }
        let point = (mouse.col, mouse.row);
        match mouse.kind {
            MouseEventKind::Drag(MouseButton::Left) => {
                self.mouse_drag(point);
            }
            MouseEventKind::Up(MouseButton::Left) => {
                self.mouse_release(point);
            }
            MouseEventKind::Down(MouseButton::Left) => {
                self.mouse_press(&mouse, previous_pane_click);
            }
            MouseEventKind::Down(MouseButton::Right) => {
                self.context_menu_press(point);
            }
            MouseEventKind::ScrollUp => self.mouse_scroll(point, -1),
            MouseEventKind::ScrollDown => self.mouse_scroll(point, 1),
            MouseEventKind::ScrollLeft | MouseEventKind::ScrollRight | MouseEventKind::Moved => {
                return MouseOutcome::Unhandled;
            }
            _ => {}
        }
        self.sched.mark_dirty(std::time::Instant::now());
        MouseOutcome::Changed
    }

    /// `mobile.rs::handle_navigate_mouse`: wheel moves the switcher
    /// list ±2; the close chip cancels; a target press commits.
    fn mobile_navigate_mouse(&mut self, mouse: MouseInput) {
        let point = (mouse.col, mouse.row);
        match mouse.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let delta: isize = if matches!(mouse.kind, MouseEventKind::ScrollUp) {
                    -2
                } else {
                    2
                };
                let next = (self.shell_state.mobile_switcher_scroll as isize + delta)
                    .max(0)
                    .min(self.hit_map.mobile_max_scroll as isize)
                    as usize;
                self.shell_state.mobile_switcher_scroll = next;
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if contains(self.hit_map.mobile_close, point) {
                    self.on_navigate(super::input::Navigate::Cancel);
                    return;
                }
                let target = self
                    .hit_map
                    .mobile_targets
                    .iter()
                    .find(|(rect, _)| contains(*rect, point))
                    .map(|(_, target)| target.clone());
                if let Some(target) = target {
                    self.on_mobile_target(&target);
                }
            }
            _ => {}
        }
    }

    /// Wheel: agent/workspace list bodies scroll by the reference's
    /// unit step. Over a pane the VT scrolls by `mouse_scroll_lines` —
    /// or the program gets the SGR wheel report when it enabled mouse
    /// tracking.
    fn mouse_scroll(&mut self, point: (u16, u16), dir: isize) {
        let hits = &self.hit_map;
        if contains(hits.agent_body, point) {
            let next = if dir < 0 {
                self.shell_state.agent_scroll.saturating_sub(1)
            } else {
                self.shell_state
                    .agent_scroll
                    .saturating_add(1)
                    .min(hits.agent_max_scroll)
            };
            if next != self.shell_state.agent_scroll {
                self.shell_state.agent_scroll = next;
            }
            return;
        }
        if contains(hits.workspace_body, point) {
            let next = if dir < 0 {
                self.shell_state.workspace_scroll.saturating_sub(1)
            } else {
                self.shell_state
                    .workspace_scroll
                    .saturating_add(1)
                    .min(hits.workspace_max_scroll)
            };
            if next != self.shell_state.workspace_scroll {
                self.shell_state.workspace_scroll = next;
            }
            return;
        }
        // Tab row + its buttons: wheel advances tabs like the reference's
        // NextTab binding (focus the adjacent tab's remembered pane).
        if hits.tabs.iter().any(|(rect, _)| contains(*rect, point))
            || contains(hits.tab_scroll_left, point)
            || contains(hits.tab_scroll_right, point)
            || contains(hits.new_tab, point)
        {
            self.focus_adjacent_tab(dir);
        }
    }
}

/// `pane_scrollbar_offset`: row → VT scroll offset via the hit's
/// metrics — `offset_from_bottom` space.
fn pane_scrollbar_offset(
    hit: &crate::chrome::render::PaneHit,
    row: u16,
    grab_row_offset: Option<u16>,
) -> Option<usize> {
    let track = hit.scrollbar_rect?;
    let metrics = hit.scroll?;
    (metrics.max_offset_from_bottom > 0).then(|| match grab_row_offset {
        Some(grab) => scroll::scrollbar_offset_from_drag_row(metrics, track, row, grab),
        None => scroll::scrollbar_offset_from_row(metrics, track, row),
    })
}
