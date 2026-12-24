// Derived from herdr src/client/shell/agent_sidebar.rs (Apache-2.0).

use std::collections::HashMap;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
    widgets::{Paragraph, Widget},
};

use super::agent_folds::AgentFolds;
use super::agent_helper_folds::{FoldInput, FoldedEntry, fold_panel_entries};
use super::agent_worker_names::{WorkerNaming, worker_naming};
use super::agents::{AgentListOrder, ordered_agent_pane_ids_among};
use super::render::{display_width, put_text};
use super::snapshot::{ClientEndpointId, ClientShellSnapshot, ClientShellWorkspace};
use super::spans::resolved_token_spans;
use super::status::{AgentStatus, status_color, status_icon, status_text};
use super::tokens::{self, ResolvedToken, ResolvedTokenKind};

pub(crate) struct AgentRow {
    pub pane_id: String,
    pub workspace_id: String,
    /// How long ago the agent's state changed, when its core reports that.
    pub age: Option<String>,
    /// Whether the row's workspace token names its space. A hidden worker's
    /// shows the worker's own name instead.
    pub names_space: bool,
    pub status: AgentStatus,
    pub focused: bool,
    pub rows: Vec<Vec<ResolvedToken>>,
    /// The tree lines to the row's left, outermost level first: one entry
    /// per nesting level under the row of the terminal this agent was
    /// started from, `true` when a later sibling follows at that level.
    /// Empty for an ordinary row. See `agent_nesting::levels_by_group`.
    pub levels: Vec<bool>,
    /// `Some(true)` on an expanded parent (`▾`), `Some(false)` on a folded
    /// parent whose helpers are all `Blocked` (`▸`).
    pub parent_toggle: Option<bool>,
    /// `true` when this folded parent hides the focused agent.
    pub hides_focused: bool,
    pub compact: bool,
}

impl AgentRow {
    /// The nesting depth: 0 for an ordinary row.
    #[cfg(test)]
    pub(crate) fn depth(&self) -> usize {
        self.levels.len()
    }

    /// Removes rows that only name the space. Under a space header, or a filter that
    /// already names the space, such a row repeats it and costs a line per agent.
    pub(crate) fn drop_space_only_rows(&mut self) {
        if !self.names_space {
            return;
        }
        self.rows.retain(|row| {
            !row.iter()
                .all(|token| matches!(token.kind, ResolvedTokenKind::Workspace(_)))
        });
    }
}

/// The header of one space's agents in a grouped list.
pub(crate) struct SpaceHeader {
    /// What the header shows: the space name, with its machine in a list
    /// across machines.
    pub label: String,
    /// The space name the header folds.
    pub space: String,
    /// The first space of that name.
    pub workspace_id: String,
    /// The space's agents are folded away.
    pub collapsed: bool,
    /// Agents in the space, shown while they are folded away.
    pub agents: usize,
    /// The space is collapsed and holds the focused agent.
    pub contains_focused: bool,
}

/// What an entry of an agents list is, for the space around it and the
/// count of what is out of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowKind {
    /// A header over the agents that follow.
    Header,
    Agent(AgentStatus),
    /// A line about agents that are not listed.
    Note,
}

/// One entry of the agents panel: an agent, or (grouped by space) the
/// name of the space whose agents follow.
pub(crate) enum PanelRow {
    Space(SpaceHeader),
    Agent(AgentRow),
    HelperSummary {
        endpoint_id: ClientEndpointId,
        parent_pane_id: String,
        hidden_count: usize,
        levels: Vec<bool>,
    },
    PinnedHeader {
        count: usize,
        expanded: bool,
        contains_focused: bool,
    },
    IdleHeader {
        count: usize,
        expanded: bool,
        contains_focused: bool,
    },
}

impl PanelRow {
    pub(super) fn lines(&self) -> usize {
        match self {
            PanelRow::Agent(row) if !row.compact => row.rows.len(),
            _ => 1,
        }
    }

    pub(super) fn kind(&self) -> RowKind {
        match self {
            PanelRow::Space(_) | PanelRow::PinnedHeader { .. } | PanelRow::IdleHeader { .. } => {
                RowKind::Header
            }
            PanelRow::Agent(row) => RowKind::Agent(row.status),
            PanelRow::HelperSummary { .. } => RowKind::Note,
        }
    }

    pub(crate) fn encloses_focused(&self) -> bool {
        match self {
            PanelRow::Space(header) => header.contains_focused,
            PanelRow::PinnedHeader {
                contains_focused, ..
            }
            | PanelRow::IdleHeader {
                contains_focused, ..
            } => *contains_focused,
            PanelRow::Agent(row) => row.hides_focused,
            PanelRow::HelperSummary { .. } => false,
        }
    }

    pub(super) fn is_open_header(&self) -> bool {
        matches!(
            self,
            PanelRow::Space(SpaceHeader {
                collapsed: false,
                ..
            }) | PanelRow::PinnedHeader { expanded: true, .. }
                | PanelRow::IdleHeader { expanded: true, .. }
        )
    }
}

#[cfg(test)]
pub(crate) fn panel_rows(
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    folded: &std::collections::HashSet<String>,
) -> Vec<PanelRow> {
    panel_rows_with_folds(snapshot, config, &AgentFolds::from_local(folded))
}

/// The panel's entries for a single machine. See `panel_rows_among`.
pub(crate) fn panel_rows_with_folds(
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    folds: &AgentFolds<'_>,
) -> Vec<PanelRow> {
    let spaces = super::agent_filter::space_labels(snapshot);
    panel_rows_among(snapshot, config, folds, &spaces)
}

/// The panel's entries. Sorted by space, with `agent_panel_space_headers`
/// on, no agent view and no chip filter, a header with the space's name
/// opens each run of agents whose spaces share that name, and a folded
/// space keeps only its header. Agents of fewer than two spaces get no
/// header: it would repeat what every row already says. Otherwise the list
/// stays flat, narrowed to the filter's space when one is chosen.
///
/// With worker nesting on, a panel sorted by space and not showing an agent
/// view also nests a worker's row under its parent's, headers or not
/// (`agent_panel_nests_workers`).
pub(crate) fn panel_rows_among(
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    folds: &AgentFolds<'_>,
    spaces: &[(&ClientShellWorkspace, &str)],
) -> Vec<PanelRow> {
    let filter = folds
        .filter
        .and_then(|filter| filter.space_among(&ClientEndpointId::Local, spaces));
    let ordered = ordered_agent_pane_ids_among(
        snapshot,
        spaces,
        AgentListOrder {
            sort: config.agent_panel_sort,
            space: filter,
            collapsed: None,
            tree: false,
        },
    );
    let now_ms = super::agent_age::unix_ms_now();
    let mut inputs = Vec::with_capacity(ordered.len());
    let mut agents = Vec::with_capacity(ordered.len());
    for pane_id in &ordered {
        let Some(agent) = snapshot
            .agents
            .iter()
            .find(|agent| agent.pane_id == *pane_id)
        else {
            continue;
        };
        let Some(row) = agent_row_at(snapshot, pane_id, config, None, now_ms) else {
            continue;
        };
        inputs.push(FoldInput {
            endpoint_id: ClientEndpointId::Local,
            workspace_id: agent.workspace_id.as_str(),
            space_label: Some(super::agent_filter::space_name(spaces, &agent.workspace_id)),
            pane_id: agent.pane_id.as_str(),
            parent: agent.parent.as_deref(),
            status: agent.agent_status,
            focused: agent.focused,
        });
        agents.push(Some(row));
    }
    // Whether something above the row already names its space.
    let mut space_named = filter.is_some();
    fold_panel_entries(&inputs, snapshot.agent_view_label.as_deref(), config, folds)
        .into_iter()
        .filter_map(|entry| match entry {
            FoldedEntry::Space {
                workspace_id,
                label,
                collapsed,
                count,
                contains_focused,
                ..
            } => {
                space_named = true;
                Some(PanelRow::Space(SpaceHeader {
                    label: label.clone(),
                    space: label,
                    workspace_id,
                    collapsed,
                    agents: count,
                    contains_focused,
                }))
            }
            FoldedEntry::Agent {
                input_index,
                levels,
                parent_toggle,
                hides_focused,
            } => {
                let mut row = agents[input_index].take()?;
                row.levels = levels;
                row.parent_toggle = parent_toggle;
                row.hides_focused = hides_focused;
                if space_named {
                    row.drop_space_only_rows();
                }
                Some(PanelRow::Agent(row))
            }
            FoldedEntry::HelperSummary {
                endpoint_id,
                parent_pane_id,
                hidden_count,
                levels,
            } => Some(PanelRow::HelperSummary {
                endpoint_id,
                parent_pane_id,
                hidden_count,
                levels,
            }),
            FoldedEntry::PinnedHeader {
                count,
                expanded,
                contains_focused,
            } => Some(PanelRow::PinnedHeader {
                count,
                expanded,
                contains_focused,
            }),
            FoldedEntry::IdleHeader {
                count,
                expanded,
                contains_focused,
            } => {
                space_named = filter.is_some();
                Some(PanelRow::IdleHeader {
                    count,
                    expanded,
                    contains_focused,
                })
            }
        })
        .collect()
}

/// A group's header: its name, and at the right edge the control that folds
/// its agents away, `▾`, or brings them back, with their count, `3 ▸`.
/// Returns the control's hit area; the rest of a space's header only names
/// the space.
pub(crate) fn render_space_header(
    buffer: &mut Buffer,
    rect: Rect,
    label: &str,
    folded: Option<usize>,
    config: &super::ClientShellConfig,
) -> Option<Rect> {
    if rect.is_empty() {
        return None;
    }
    let control = match folded {
        Some(agents) => format!("{agents} ▸"),
        None => "▾".to_owned(),
    };
    let control_width = display_width(&control).saturating_add(1).min(rect.width);
    put_text(
        buffer,
        rect.x.saturating_add(1),
        rect.y,
        rect.width.saturating_sub(1 + control_width),
        label,
        Style::default()
            .fg(config.palette.overlay0)
            .add_modifier(Modifier::BOLD),
    );
    let width = display_width(&control).min(rect.width);
    put_text(
        buffer,
        rect.right() - width,
        rect.y,
        width,
        &control,
        Style::default().fg(config.palette.accent),
    );
    config
        .mouse_capture
        .then(|| Rect::new(rect.right() - control_width, rect.y, control_width, 1))
}

/// The header of the `pinned` or `idle` group, drawn as a space's is. The
/// whole line folds it. Returns that line's hit area.
pub(super) fn render_section_header(
    buffer: &mut Buffer,
    rect: Rect,
    label: &str,
    count: usize,
    expanded: bool,
    config: &super::ClientShellConfig,
) -> Option<Rect> {
    render_space_header(buffer, rect, label, (!expanded).then_some(count), config)
        .map(|_| Rect::new(rect.x, rect.y, rect.width, 1))
}

#[cfg(test)]
pub(crate) fn agent_row(
    snapshot: &ClientShellSnapshot,
    pane_id: &str,
    config: &super::ClientShellConfig,
    machine: Option<&str>,
) -> Option<AgentRow> {
    agent_row_at(
        snapshot,
        pane_id,
        config,
        machine,
        super::agent_age::unix_ms_now(),
    )
}

/// `agent_row` with the clock its age is counted from.
pub(crate) fn agent_row_at(
    snapshot: &ClientShellSnapshot,
    pane_id: &str,
    config: &super::ClientShellConfig,
    machine: Option<&str>,
    now_ms: u64,
) -> Option<AgentRow> {
    let agent = snapshot
        .agents
        .iter()
        .find(|agent| agent.pane_id == pane_id)?;
    let workspace = snapshot
        .workspaces
        .iter()
        .find(|workspace| workspace.workspace_id == agent.workspace_id)?;
    let tab = snapshot.tabs.iter().find(|tab| tab.tab_id == agent.tab_id);
    let pane = snapshot
        .panes
        .iter()
        .find(|pane| pane.pane_id == agent.pane_id);
    let tab_count = snapshot
        .tabs
        .iter()
        .filter(|candidate| candidate.workspace_id == agent.workspace_id)
        .count();
    let tab_label = tab
        .filter(|tab| tab_count > 1 || tab.custom_label)
        .map(|tab| tab.label.as_str());
    let labels = agent
        .state_labels
        .iter()
        .cloned()
        .collect::<HashMap<_, _>>();
    let tokens = agent.tokens.iter().cloned().collect::<HashMap<_, _>>();
    let state_text = labels
        .get(status_text(agent.agent_status))
        .map(String::as_str)
        .unwrap_or_else(|| sidebar_status_text(agent.agent_status));
    let canonical_agent = agent
        .agent
        .as_deref()
        .and_then(super::detect::parse_agent_label);
    // A hidden worker's row reads as the worker's own name, as the Herdr app
    // shows it, whether the row is nested or flat: its workspace and tab are
    // its parent's, so the name takes the slot that would show them.
    let naming = if agent.worker_popup {
        let own_name = agent.name.as_deref().filter(|name| !name.trim().is_empty());
        worker_naming(
            config.agents.rows_for_agent(canonical_agent),
            own_name,
            &agent.pane_id,
        )
    } else {
        WorkerNaming::default()
    };
    // A worker's name never reaches the agent token except through its own
    // slot: shown in another slot already, it is not repeated here.
    let agent_label = naming.agent.or_else(|| {
        let name = agent.name.as_deref().filter(|_| !agent.worker_popup);
        agent
            .display_agent
            .as_deref()
            .or(name)
            .or(agent.agent.as_deref())
            .or(agent.title.as_deref())
    });
    let rows = tokens::agent_rows(
        &config.agents,
        tokens::AgentTokenContext {
            machine,
            workspace: naming.workspace.unwrap_or(&workspace.label),
            tab: tab_label.filter(|_| !naming.hide_tab),
            pane: naming.pane_and_titles.or_else(|| {
                agent
                    .title
                    .as_deref()
                    .or_else(|| pane.and_then(|pane| pane.label.as_deref()))
            }),
            agent_label,
            terminal_title: naming.pane_and_titles.or(agent.terminal_title.as_deref()),
            terminal_title_stripped: naming
                .pane_and_titles
                .or(agent.terminal_title_stripped.as_deref()),
            canonical_agent,
            reason: agent.reason.as_deref(),
            status_message: agent.status_msg.as_deref(),
            tokens: &tokens,
        },
        state_text,
    );
    Some(AgentRow {
        pane_id: agent.pane_id.clone(),
        workspace_id: agent.workspace_id.clone(),
        age: agent
            .status_ms
            .map(|changed_at| super::agent_age::age_label(changed_at, now_ms)),
        names_space: naming.workspace.is_none(),
        status: agent.agent_status,
        focused: agent.focused,
        rows,
        levels: Vec::new(),
        parent_toggle: None,
        hides_focused: false,
        compact: config.compact_sidebar,
    })
}

pub(super) fn helper_toggle_rect(rect: Rect) -> Option<Rect> {
    (rect.height > 0 && rect.width >= 3).then(|| Rect::new(rect.right() - 2, rect.y, 2, 1))
}

pub(super) fn render_helper_summary(
    buffer: &mut Buffer,
    rect: Rect,
    hidden_count: usize,
    levels: &[bool],
    config: &super::ClientShellConfig,
) {
    let secondary = Style::default().fg(config.palette.overlay0);
    let tree = super::agent_nesting::tree_lines(levels, true);
    let noun = if hidden_count == 1 {
        "helper"
    } else {
        "helpers"
    };
    let spans = vec![
        ratatui::text::Span::raw(" "),
        ratatui::text::Span::styled(tree, secondary),
        ratatui::text::Span::styled(format!("▸ +{hidden_count} {noun}"), secondary),
    ];
    Paragraph::new(Line::from(spans)).render(Rect::new(rect.x, rect.y, rect.width, 1), buffer);
}

#[path = "agent_row_render.rs"]
mod row_render;
pub(crate) use row_render::render_agent_row;
use row_render::sidebar_status_text;
