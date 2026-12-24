// Derived from herdr src/client/shell/global_menu.rs, overlay_input.rs and
// mouse.rs (Apache-2.0).
//
//! The sidebar footer's `menu` launcher: clicking it opens the global
//! command menu above the footer, where the pointer and Up/Down/Enter
//! pick a row. Every row dispatches the action its keybind dispatches.
use super::input::{MouseButton, MouseEventKind, MouseInput, TerminalKey};
use super::mouse::contains;
use super::*;
use crate::chrome::global_menu::{GlobalMenu, GlobalMenuItem, items_for_shell};
use crossterm::event::KeyCode;

impl App {
    /// The rows for the live state: the update row appears while an
    /// update waits or the running version's notes are cached.
    pub(super) fn global_menu_items(&self) -> Vec<GlobalMenuItem> {
        items_for_shell(
            self.update_ready_version().is_some() || self.restart_ready.is_some(),
            super::update_modal::running_notes(&self.update_state).is_some(),
            self.shell.pinned_agents,
            self.focused_agent_pin_state().unwrap_or(false),
        )
    }

    pub(super) fn toggle_global_menu(&mut self) {
        if self.global_menu.is_some() {
            self.global_menu = None;
        } else {
            self.global_menu = Some(GlobalMenu::default());
        }
        self.sched.mark_dirty(Instant::now());
    }

    pub(super) fn move_global_menu_selection(&mut self, delta: isize) {
        let count = self.global_menu_items().len();
        if let Some(menu) = self.global_menu.as_mut() {
            menu.highlighted = (menu.highlighted as isize + delta)
                .clamp(0, count.saturating_sub(1) as isize) as usize;
        }
    }

    /// Runs the row's action with the menu already closed, so the action's
    /// own overlay is the only one open.
    pub(super) fn activate_global_menu_item(&mut self, index: usize) {
        let Some(item) = self.global_menu_items().into_iter().nth(index) else {
            return;
        };
        self.global_menu = None;
        use crate::chrome::global_menu::GlobalMenuAction as Action;
        use crate::input::KeybindAction as A;
        match item.action {
            Action::Settings => self.on_action(A::Settings, self.area.0),
            Action::Keybinds => self.on_action(A::Help, self.area.0),
            Action::ReloadConfig => self.on_action(A::ReloadConfig, self.area.0),
            Action::TogglePinAgent => self.on_action(A::TogglePinAgent, self.area.0),
            Action::TogglePinnedAgents => self.on_action(A::TogglePinnedAgents, self.area.0),
            Action::Detach => self.on_action(A::Detach, self.area.0),
            Action::WhatsNew => self.open_update(),
        }
        self.sched.mark_dirty(Instant::now());
    }

    /// Keys while the menu is open — the reference's GlobalMenu branch:
    /// Esc closes, Up/Down (and `k`/`j`) move, Enter activates, every
    /// other key is swallowed.
    pub(super) fn global_menu_key(&mut self, key: &TerminalKey) {
        let combo = crate::input::terminal_key_of(key);
        if self.global_menu.is_none() {
            return;
        }
        match combo.code {
            KeyCode::Esc => self.global_menu = None,
            KeyCode::Up | KeyCode::Char('k') => self.move_global_menu_selection(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_global_menu_selection(1),
            KeyCode::Enter => {
                if let Some(menu) = self.global_menu.as_ref() {
                    let index = menu.highlighted;
                    self.activate_global_menu_item(index);
                }
            }
            _ => {}
        }
        self.sched.mark_dirty(Instant::now());
    }

    /// Pointer while the menu is open — the reference highlights on move;
    /// a left press on the launcher toggles, on a row activates, anywhere
    /// else closes.
    pub(super) fn global_menu_mouse(&mut self, mouse: MouseInput) {
        if self.global_menu.is_none() {
            return;
        }
        let point = (mouse.col, mouse.row);
        let row_hit = self
            .hit_map
            .global_menu_rows
            .iter()
            .find(|(rect, _)| contains(*rect, point))
            .map(|(_, index)| *index);
        match mouse.kind {
            MouseEventKind::Moved | MouseEventKind::Drag(_) => {
                if let (Some(index), Some(menu)) = (row_hit, self.global_menu.as_mut()) {
                    menu.highlighted = index;
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if contains(self.hit_map.global_launcher, point) {
                    self.toggle_global_menu();
                } else if let Some(index) = row_hit {
                    self.activate_global_menu_item(index);
                } else {
                    self.global_menu = None;
                }
            }
            _ => {}
        }
    }
}
