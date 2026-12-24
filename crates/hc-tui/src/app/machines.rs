//! hc-tui only: the machines popup (`keys.machines`). Enter or a click on a
//! remote SSH machine that is not online runs `hc machine login` in a popup
//! terminal on the core's machine; that command also connects. A `--via` or
//! peer-to-peer `network` machine has no SSH login, so it is only sent
//! `machine.connect`. States that cannot be resolved by logging in or dialing
//! (`blocked`, `inbound_only`, `needs_update`) take no Enter action.
//! The machine menu's Log in does what Enter does without opening the popup.
//!
//! Every such state logs in, not only `needs_login`: an ssh that waits for
//! a person (Tailscale SSH check mode) is reported as `unreachable`.
use super::input::{MouseButton, MouseEventKind, MouseInput, TerminalKey};
use super::mouse::contains;
use super::*;
use crate::chrome::machines::EnterAction;
use crate::chrome::snapshot::ClientEndpointStatus;
use crate::config::{CustomCommandAction, CustomCommandKeybind};
use crate::operations::{Action, MachineOp};
use crate::popup_size::PopupSize;
use crossterm::event::KeyCode;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;

/// The open popup. It stays open under the login terminal, so closing that
/// returns here.
pub(super) struct MachinesPopup {
    /// Held by identity, so a changing list never moves the highlight.
    pub selected: ClientEndpointId,
}

/// What the login terminal runs under `sh`. A failed login stays on screen
/// until Enter or `Ctrl+C`; `trap` keeps a `Ctrl+C` that interrupts the
/// login from closing it, and `stty`/`dd` discard keys typed during the
/// login, so an early Enter does not. The terminal's environment names the
/// core's socket only as `HC_TERMINAL_SOCKET`, which `hc` does not read.
const LOGIN_SCRIPT: &str = r#"trap : INT; [ -n "$HC_TERMINAL_SOCKET" ] && export HC_SOCKET="${HC_SOCKET:-$HC_TERMINAL_SOCKET}"; hc machine login "$1" || { tty=$(stty -g 2>/dev/null) && { stty -icanon min 0 time 0; dd bs=4096 count=1; stty "$tty"; } >/dev/null 2>&1; printf "\nLogin failed. Press Enter to close.\n"; read -r _; }"#;

/// The shell line of the login terminal. `sh -c` because the core's shell
/// need not be POSIX.
pub(super) fn login_line(machine: &str) -> String {
    format!(
        "sh -c '{LOGIN_SCRIPT}' sh {}",
        super::creation::shell_quote(machine)
    )
}

/// A login terminal, from the request until it closes.
pub(super) struct Login {
    /// `None` until `terminal.run` replies.
    terminal: Option<String>,
}

impl Login {
    pub(super) fn started(&self) -> bool {
        self.terminal.is_some()
    }
}

impl App {
    pub(super) fn open_machines(&mut self) {
        self.machines = Some(MachinesPopup {
            selected: ClientEndpointId::Local,
        });
        self.sched.mark_dirty(Instant::now());
    }

    fn move_machine_selection(&mut self, delta: isize) {
        let Some(popup) = self.machines.as_mut() else {
            return;
        };
        let endpoints = &self.projection.endpoints;
        let current = endpoints
            .iter()
            .position(|endpoint| endpoint.endpoint_id == popup.selected)
            .unwrap_or(0);
        let next = current
            .saturating_add_signed(delta)
            .min(endpoints.len().saturating_sub(1));
        if let Some(endpoint) = endpoints.get(next) {
            popup.selected = endpoint.endpoint_id.clone();
        }
    }

    /// True while hc-tui's own stream and rpc links to the core are up. When
    /// either is down the projection reads every remote as reconnecting or
    /// attention, so no remote's state says it needs a login.
    fn core_link_online(&self) -> bool {
        use crate::project::cache::{rpc_offline, stream_offline};
        !stream_offline(&self.view) && !rpc_offline(&self.view)
    }

    /// What Enter does on `id`. Local, an online machine and any machine
    /// while the core link is down have nothing to do.
    pub(super) fn machine_enter_action(&self, id: &ClientEndpointId) -> EnterAction {
        let ClientEndpointId::Remote(machine) = id else {
            return EnterAction::Nothing;
        };
        if !self.core_link_online() {
            return EnterAction::Nothing;
        }
        let down = self.projection.endpoints.iter().any(|endpoint| {
            &endpoint.endpoint_id == id && endpoint.status != ClientEndpointStatus::Online
        });
        if !down {
            return EnterAction::Nothing;
        }
        let listed = self
            .view
            .machines
            .iter()
            .flatten()
            .find(|listed| &listed.name == machine);
        if let Some(listed) = listed {
            if matches!(
                listed.state.as_str(),
                "blocked" | "inbound_only" | "needs_update"
            ) {
                return EnterAction::Nothing;
            }
            if listed.via || listed.network {
                return EnterAction::Connect;
            }
        }
        EnterAction::LogIn
    }

    /// Whether `n` on `id` can open a new workspace: the core link up,
    /// and the machine `Local` or online. Offline machines have Enter (log
    /// in) as their way in instead.
    fn machine_takes_new_workspace(&self, id: &ClientEndpointId) -> bool {
        if !self.core_link_online() {
            return false;
        }
        match id {
            ClientEndpointId::Local => true,
            ClientEndpointId::Remote(_) => self.projection.endpoints.iter().any(|listed| {
                &listed.endpoint_id == id && listed.status == ClientEndpointStatus::Online
            }),
        }
    }

    /// `n` on the highlighted machine: New workspace on it. Closing first,
    /// so the name prompt, when enabled, shows on its own; a machine that
    /// is not online, and a core link that is down, do nothing — `Enter`
    /// (log in) is the way in for those.
    fn new_terminal_on_selected(&mut self) {
        let selected = self.machines.as_ref().map(|popup| popup.selected.clone());
        match selected {
            Some(id) if self.machine_takes_new_workspace(&id) => {
                self.machines = None;
                match id {
                    ClientEndpointId::Local => self.new_workspace_on_machine(None),
                    ClientEndpointId::Remote(name) => self.new_workspace_on_machine(Some(&name)),
                }
            }
            _ => {}
        }
    }

    /// Enter on the highlighted machine.
    fn activate_machine(&mut self) {
        let selected = self.machines.as_ref().map(|popup| popup.selected.clone());
        if let Some(ClientEndpointId::Remote(machine)) = selected {
            self.log_in_or_connect(machine);
        }
    }

    /// Enter in the popup, and Log in in the machine menu.
    pub(super) fn log_in_or_connect(&mut self, machine: String) {
        match self.machine_enter_action(&ClientEndpointId::Remote(machine.clone())) {
            EnterAction::LogIn => self.open_machine_login(&machine),
            EnterAction::Connect => self.connect_machine(machine),
            EnterAction::Nothing => {}
        }
    }

    fn connect_machine(&mut self, machine: String) {
        self.submit_action(Action::Machine(MachineOp::Connect { machine }));
    }

    /// A `machine = "local"` popup command: it runs on the core's machine.
    fn open_machine_login(&mut self, machine: &str) {
        let command = CustomCommandKeybind {
            bindings: Default::default(),
            label: "machine login".into(),
            command: login_line(machine),
            action: CustomCommandAction::Popup,
            description: None,
            // A wrapped URL copies with line breaks in it.
            width: Some(PopupSize::Percent(100)),
            height: Some(PopupSize::Percent(80)),
            persistent: false,
            local: true,
        };
        // Set first: it sizes the terminal the command asks for.
        self.machine_login = Some(Login { terminal: None });
        let before = self.pending_actions;
        self.run_custom_command(&command);
        // Without a submitted request (a float run in flight, a link down)
        // no terminal will ever come for this login.
        if self.pending_actions == before {
            self.machine_login = None;
        }
    }

    /// A one-shot popup terminal was created: while a login waits for its
    /// terminal this is it, since a pending popup holds all input.
    pub(super) fn machine_login_started(&mut self, terminal: &str) {
        if let Some(login) = self.machine_login.as_mut() {
            login.terminal.get_or_insert_with(|| terminal.to_owned());
        }
    }

    /// Whether the one-shot popup being opened or shown is a login terminal.
    pub(super) fn shows_machine_login(&self) -> bool {
        self.machine_login
            .as_ref()
            .is_some_and(|login| match &login.terminal {
                None => true,
                Some(terminal) => self
                    .popup
                    .as_ref()
                    .is_some_and(|popup| &popup.terminal == terminal),
            })
    }

    /// A popup terminal closed. After a login, only the machine list is out
    /// of date: `hc machine login` connects before it exits.
    pub(super) fn machine_login_closed(&mut self, terminal: &str) {
        let closed = self
            .machine_login
            .take_if(|login| login.terminal.as_deref() == Some(terminal));
        if closed.is_some() {
            self.watcher.refresh_machines();
        }
    }

    /// Draws the open popup over a dimmed backdrop and records its row hit
    /// areas; returns its outer rect (empty when it did not paint). It steps
    /// aside while its login terminal is up.
    pub(super) fn render_machines(&mut self, buf: &mut Buffer) -> Rect {
        self.hit_map.machine_rows.clear();
        let Some(machines) = self.machines.as_ref().filter(|_| self.popup.is_none()) else {
            return Rect::default();
        };
        for cell in &mut buf.content {
            cell.modifier = Modifier::from_bits_truncate(cell.modifier.bits() & !0xf000);
        }
        crate::chrome::popup_frame::dim_backdrop(
            buf,
            &self.shell.palette,
            self.shell.popup_backdrop,
            None,
        );
        self.want_cursor.pos = None;
        self.want_cursor.anchor = None;
        let enter = self.machine_enter_action(&machines.selected);
        let can_new_workspace = self.machine_takes_new_workspace(&machines.selected);
        let (rows, area) = crate::chrome::machines::render(
            buf,
            &self.projection.endpoints,
            &machines.selected,
            enter,
            can_new_workspace,
            &self.shell.palette,
            self.shell.popup_shadow,
        );
        self.hit_map.machine_rows = rows;
        area
    }

    /// Esc closes, Up/Down (and `k`/`j`) move, Enter activates, every
    /// other key is swallowed.
    pub(super) fn machines_key(&mut self, key: &TerminalKey) {
        match crate::input::terminal_key_of(key).code {
            KeyCode::Esc => self.machines = None,
            KeyCode::Up | KeyCode::Char('k') => self.move_machine_selection(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_machine_selection(1),
            KeyCode::Enter => self.activate_machine(),
            // `n` on a row: the machine menu's New workspace, from the
            // popup — a workspace with a terminal on that machine, even an
            // empty one. Local and online machines only.
            KeyCode::Char('n') => self.new_terminal_on_selected(),
            _ => {}
        }
        self.sched.mark_dirty(Instant::now());
    }

    /// A left press on a row highlights and activates it; every other
    /// mouse event is swallowed.
    pub(super) fn machines_mouse(&mut self, mouse: MouseInput) {
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return;
        }
        let hit = self
            .hit_map
            .machine_rows
            .iter()
            .find(|(rect, _)| contains(*rect, (mouse.col, mouse.row)))
            .map(|(_, id)| id.clone());
        if let (Some(id), Some(popup)) = (hit, self.machines.as_mut()) {
            popup.selected = id;
            self.activate_machine();
        }
    }
}
