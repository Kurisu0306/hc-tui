//! External focus requests delivered through the core-only `hc-tui-focus` document.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use super::*;
use crate::chrome::navigate::WorkspaceNavigationTarget;
use crate::chrome::snapshot::{ClientEndpointId, ClientEndpointStatus};
use crate::input::KeybindAction as A;

pub(crate) const FOCUS_DOC_NAME: &str = "hc-tui-focus";

#[derive(Debug, Clone, Deserialize)]
struct FocusRequest {
    schema: u32,
    id: String,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    machine: Option<String>,
    target: FocusTarget,
}

#[derive(Debug, Clone, Deserialize)]
struct FocusTarget {
    #[serde(default)]
    machine: Option<String>,
    #[serde(default)]
    terminal: Option<String>,
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    space: Option<String>,
    #[serde(default)]
    tab: Option<String>,
}

fn non_empty_trimmed(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

fn parse_focus_request(value: &Value) -> Option<FocusRequest> {
    if value.is_null() {
        return None;
    }
    let mut req = FocusRequest::deserialize(value).ok()?;
    if req.schema != 1 {
        return None;
    }
    req.id = req.id.trim().to_owned();
    if req.id.is_empty() {
        return None;
    }
    req.from = non_empty_trimmed(req.from.as_deref()).map(str::to_owned);
    // `target.machine` takes precedence over the top-level `machine`.
    let machine = non_empty_trimmed(req.target.machine.as_deref())
        .or_else(|| non_empty_trimmed(req.machine.as_deref()))
        .map(str::to_owned);
    req.machine = machine;
    req.target.machine = None;
    req.target.terminal = non_empty_trimmed(req.target.terminal.as_deref()).map(str::to_owned);
    req.target.space = non_empty_trimmed(req.target.space.as_deref()).map(str::to_owned);
    req.target.tab = non_empty_trimmed(req.target.tab.as_deref()).map(str::to_owned);

    let has_terminal = req.target.terminal.is_some();
    let has_index = req.target.index.is_some();
    let has_space = req.target.space.is_some();
    let has_tab = req.target.tab.is_some();

    // `tab` requires `space`; `index` does not take `machine`; and exactly one
    // target kind (`terminal`, `index`, or `space`) must be present.
    if has_tab && !has_space {
        return None;
    }
    if has_index && req.machine.is_some() {
        return None;
    }
    let kind_count = usize::from(has_terminal) + usize::from(has_index) + usize::from(has_space);
    if kind_count != 1 {
        return None;
    }
    Some(req)
}

impl App {
    /// Apply an unseen external focus request from the connected core's
    /// `hc-tui-focus` document, ignoring any baseline document present on startup,
    /// fencing state to the core id, and never interrupting locked keyboards,
    /// non-Normal modes, armed prefix chords, or overlays.
    pub(super) fn apply_focus_request(&mut self) {
        let core_id = self
            .view
            .core
            .as_ref()
            .map(|c| c.id.clone())
            .unwrap_or_default();
        if self.focus_request_core_id.as_deref() != Some(core_id.as_str()) {
            self.focus_request_core_id = Some(core_id);
            self.focus_request_doc = None;
            self.focus_request_initialized = false;
            self.last_applied_focus_id = None;
        }

        let key = hc_proto::watch::DocKey {
            machine: None,
            name: FOCUS_DOC_NAME.into(),
        };
        let Some(stored) = self
            .view
            .documents
            .get(&key)
            .filter(|d| d.read && !d.fetching && d.error.is_none())
        else {
            return;
        };

        if self
            .focus_request_doc
            .as_ref()
            .is_some_and(|prev| Arc::ptr_eq(prev, stored))
        {
            return;
        }
        let stored = Arc::clone(stored);
        self.focus_request_doc = Some(Arc::clone(&stored));

        let parsed = parse_focus_request(&stored.value);
        if !self.focus_request_initialized {
            self.focus_request_initialized = true;
            if let Some(req) = parsed {
                self.last_applied_focus_id = Some(req.id);
            }
            return;
        }

        let Some(req) = parsed else {
            return;
        };
        if self.last_applied_focus_id.as_deref() == Some(req.id.as_str()) {
            return;
        }
        self.last_applied_focus_id = Some(req.id.clone());

        let from_open_popup = self.matches_open_popup(req.from.as_deref());
        if !self.can_apply_external_focus(from_open_popup) {
            return;
        }

        if let Some(terminal) = req.target.terminal.as_deref() {
            self.apply_focus_terminal(terminal, req.machine.as_deref(), from_open_popup);
        } else if let Some(index) = req.target.index {
            self.apply_focus_agent_index(index, from_open_popup);
        } else if let Some(space) = req.target.space.as_deref() {
            self.apply_focus_space_tab(
                space,
                req.target.tab.as_deref(),
                req.machine.as_deref(),
                from_open_popup,
            );
        }
    }

    fn matches_open_popup(&self, from: Option<&str>) -> bool {
        let Some(from) = from else {
            return false;
        };
        self.popup
            .as_ref()
            .is_some_and(|popup| popup.terminal == from)
    }

    fn dismiss_focus_source_popup(&mut self) {
        match self.popup.as_ref() {
            Some(popup) if popup.persistent => self.demote_float(false),
            Some(_) => self.close_popup(),
            None => {}
        }
    }

    fn can_apply_external_focus(&self, allow_open_popup: bool) -> bool {
        self.mode == Mode::Normal
            && !self.keyboard_locked
            && !self.prefix.armed()
            && !self.quitting
            && (allow_open_popup || self.popup.is_none())
            && self.popup_pending.is_none()
            && self.peek.is_none()
            && self.dialog.is_none()
            && self.worktree.is_none()
            && self.global_menu.is_none()
            && self.machines.is_none()
            && self.machine_login.is_none()
            && self.menu.is_none()
            && !self.help
            && self.file_preview.is_none()
            && self.navigator.is_none()
            && self.update_modal.is_none()
            && self.settings.is_none()
            && self.command_overlay.is_none()
    }

    fn apply_focus_terminal(
        &mut self,
        terminal: &str,
        machine: Option<&str>,
        dismiss_source_popup: bool,
    ) {
        let addr = match (machine, terminal.split_once('/')) {
            (Some(m), Some((existing, _))) if existing != m => return,
            (Some(m), None) => format!("{m}/{terminal}"),
            _ => terminal.to_owned(),
        };
        let in_panes = self
            .projection
            .endpoints
            .iter()
            .filter(|ep| ep.status == ClientEndpointStatus::Online)
            .filter_map(|ep| ep.snapshot.as_ref())
            .any(|snap| snap.panes.iter().any(|p| p.pane_id == addr))
            || self
                .projection
                .snapshot
                .panes
                .iter()
                .any(|p| p.pane_id == addr);
        if !in_panes && !self.worker_popup_agent(&addr) {
            return;
        }
        if dismiss_source_popup {
            self.dismiss_focus_source_popup();
        }
        let endpoint_id = Self::endpoint_of(&addr);
        self.unfold_agent_space_of(&endpoint_id, &addr);
        self.activate_agent(&addr);
    }

    fn apply_focus_agent_index(&mut self, index_1_based: usize, dismiss_source_popup: bool) {
        let Some(index) = index_1_based.checked_sub(1) else {
            return;
        };
        let target_exists = if self.projection.endpoints.len() > 1 {
            index
                < crate::chrome::endpoints::online_agent_targets(
                    &self.projection.endpoints,
                    &self.projection.active_endpoint_id,
                    self.shell.agent_panel_sort,
                )
                .len()
        } else {
            index
                < crate::chrome::agents::ordered_agent_pane_ids(
                    &self.projection.snapshot,
                    self.shell.agent_panel_sort,
                )
                .len()
        };
        if !target_exists {
            return;
        }
        if dismiss_source_popup {
            self.dismiss_focus_source_popup();
        }
        let action = A::FocusAgent(index);
        if !self.endpoint_navigation(action) {
            self.layout_action(action);
        }
    }

    fn apply_focus_space_tab(
        &mut self,
        space: &str,
        tab: Option<&str>,
        machine: Option<&str>,
        dismiss_source_popup: bool,
    ) {
        let matching_endpoints: Vec<usize> = if let Some(machine) = machine {
            self.projection
                .endpoints
                .iter()
                .enumerate()
                .filter(|(_, ep)| {
                    ep.status == ClientEndpointStatus::Online
                        && matches!(&ep.endpoint_id, ClientEndpointId::Remote(name) if name == machine)
                })
                .map(|(idx, _)| idx)
                .collect()
        } else {
            let mut order: Vec<usize> = self
                .projection
                .endpoints
                .iter()
                .enumerate()
                .filter(|(_, ep)| {
                    ep.status == ClientEndpointStatus::Online
                        && ep.endpoint_id == self.projection.active_endpoint_id
                })
                .map(|(idx, _)| idx)
                .collect();
            for (idx, ep) in self.projection.endpoints.iter().enumerate() {
                if ep.status == ClientEndpointStatus::Online
                    && ep.endpoint_id != self.projection.active_endpoint_id
                {
                    order.push(idx);
                }
            }
            order
        };

        for idx in matching_endpoints {
            let Some(ep) = self.projection.endpoints.get(idx) else {
                continue;
            };
            let Some(snap) = ep.snapshot.as_ref() else {
                continue;
            };
            let Some(ws) = snap
                .workspaces
                .iter()
                .find(|w| w.label == space || w.workspace_id == space)
            else {
                continue;
            };
            let target_tab_id = if let Some(tab_name) = tab {
                snap.tabs
                    .iter()
                    .find(|t| {
                        t.workspace_id == ws.workspace_id
                            && (t.label == tab_name || t.tab_id == tab_name)
                    })
                    .map(|t| t.tab_id.clone())
            } else {
                Some(ws.active_tab_id.clone())
            };
            let Some(tab_id) = target_tab_id else {
                continue;
            };
            let ep_id = ep.endpoint_id.clone();
            let ws_id = ws.workspace_id.clone();
            let nav_target = WorkspaceNavigationTarget {
                endpoint_id: ep_id.clone(),
                workspace_id: ws_id,
                boot_id: String::new(),
                generation: None,
            };
            let pane_id = if tab.is_none() {
                self.workspace_terminal(&nav_target)
            } else if ep_id == self.projection.active_endpoint_id {
                self.projection
                    .layouts
                    .get(&tab_id)
                    .and_then(|layout| layout.focused.clone())
                    .or_else(|| {
                        snap.panes
                            .iter()
                            .find(|p| p.tab_id == tab_id && p.focused)
                            .or_else(|| snap.panes.iter().find(|p| p.tab_id == tab_id))
                            .map(|p| p.pane_id.clone())
                    })
            } else {
                snap.panes
                    .iter()
                    .find(|p| p.tab_id == tab_id && p.focused)
                    .or_else(|| snap.panes.iter().find(|p| p.tab_id == tab_id))
                    .map(|p| p.pane_id.clone())
            };
            if let Some(pane_id) = pane_id {
                if dismiss_source_popup {
                    self.dismiss_focus_source_popup();
                }
                self.focus_pane(pane_id);
                self.reveal_workspace(&nav_target);
                self.shell_state.reveal_focused_workspace = true;
                return;
            }
        }
    }
}
