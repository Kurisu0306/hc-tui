//! Key, text-commit and pointer routing for the worktree overlays
//! (issue #129) — the reference's `route_worktree_overlay_key` and its
//! mouse arm, split from `worktree` for the file-size guideline.
//!
//! Derived from herdr src/client/shell/worktrees.rs and
//! src/client/shell/mouse.rs (Apache-2.0).

use super::*;
use crate::chrome::worktree::WorktreeOverlay;
use crate::chrome::worktree_render::sync_create_path;
use crossterm::event::{KeyCode, KeyModifiers};

impl App {
    /// Keys while a worktree overlay is open — the reference's
    /// `route_worktree_overlay_key`.
    pub(super) fn worktree_key(&mut self, key: &input::TerminalKey) {
        let combo = crate::input::terminal_key_of(key);
        let busy = self.worktree.as_ref().is_some_and(WorktreeOverlay::busy);
        if combo.code == KeyCode::Esc {
            if !busy {
                self.dismiss_worktree();
            }
            return;
        }
        if combo.code == KeyCode::Enter {
            // A held Enter would walk through the confirmation and its
            // escalation on its own: the removal wants a fresh press.
            let removing = matches!(self.worktree, Some(WorktreeOverlay::Remove(_)));
            if removing && key.input.action == hc_vt::Action::Repeat {
                return;
            }
            self.submit_worktree_overlay();
            return;
        }
        match &mut self.worktree {
            Some(WorktreeOverlay::Create(create)) if !create.creating => {
                create.branch.handle_key(key);
                sync_create_path(create);
            }
            Some(WorktreeOverlay::Open(open)) if !open.opening => {
                if open.search_focused
                    && let Some(changed) = open.query.handle_key(key)
                {
                    if changed && let Some(first) = open.filtered_indices().first().copied() {
                        open.selected = first;
                    }
                    return;
                }
                match combo.code {
                    KeyCode::Up => open.move_selection(-1),
                    KeyCode::Down => open.move_selection(1),
                    KeyCode::Char('n') | KeyCode::Char('p')
                        if combo.modifiers == KeyModifiers::CONTROL =>
                    {
                        open.move_selection(if combo.code == KeyCode::Char('n') {
                            1
                        } else {
                            -1
                        });
                    }
                    KeyCode::Char('/') if !open.search_focused => {
                        open.search_focused = true;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// A text commit (paste/IME) into the overlay's focused editor. An
    /// open overlay always consumes it: with no focused editor (remove,
    /// unfocused search, a step in flight) the text is eaten, never sent
    /// to the pane behind the modal.
    pub(super) fn insert_worktree_text(&mut self, text: &str) -> bool {
        match &mut self.worktree {
            Some(WorktreeOverlay::Create(create)) if !create.creating => {
                if create.branch.insert(text) {
                    sync_create_path(create);
                }
                true
            }
            Some(WorktreeOverlay::Open(open)) if open.search_focused && !open.opening => {
                if open.query.insert(text)
                    && let Some(first) = open.filtered_indices().first().copied()
                {
                    open.selected = first;
                }
                true
            }
            Some(_) => true,
            None => false,
        }
    }

    /// Pointer while a worktree overlay is open — the reference's mouse
    /// arm: scroll moves the open selection, a row click opens it, the
    /// search row focuses the filter, cancel closes unless busy.
    pub(super) fn worktree_mouse(&mut self, mouse: input::MouseInput) {
        use input::{MouseButton, MouseEventKind};
        let point = (mouse.col, mouse.row);
        let contains = |rect: ratatui::layout::Rect| {
            rect.contains(ratatui::layout::Position::new(point.0, point.1))
        };
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                if let Some(WorktreeOverlay::Open(open)) = &mut self.worktree {
                    open.move_selection(-1);
                }
            }
            MouseEventKind::ScrollDown => {
                if let Some(WorktreeOverlay::Open(open)) = &mut self.worktree {
                    open.move_selection(1);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let busy = self.worktree.as_ref().is_some_and(WorktreeOverlay::busy);
                if contains(self.worktree_hits.cancel) {
                    if !busy {
                        self.dismiss_worktree();
                    }
                } else if contains(self.worktree_hits.search) {
                    if let Some(WorktreeOverlay::Open(open)) = &mut self.worktree {
                        open.search_focused = true;
                    }
                } else if let Some((_, index)) = self
                    .worktree_hits
                    .rows
                    .iter()
                    .find(|(rect, _)| contains(*rect))
                    .copied()
                {
                    if let Some(WorktreeOverlay::Open(open)) = &mut self.worktree {
                        open.selected = index;
                    }
                    self.submit_worktree_open();
                } else if contains(self.worktree_hits.primary) {
                    self.submit_worktree_overlay();
                }
            }
            _ => {}
        }
    }
}
