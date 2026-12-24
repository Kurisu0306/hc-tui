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
use super::agents::ordered_agent_pane_ids;
use super::render::put_text;
use super::snapshot::{ClientEndpointId, ClientShellSnapshot};
use super::spans::resolved_token_spans;
use super::status::{AgentStatus, status_color, status_icon, status_text};
use super::tokens::{self, ResolvedToken, ResolvedTokenKind};

pub(crate) struct AgentRow {
    pub pane_id: String,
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

#[cfg(test)]
impl AgentRow {
    /// The nesting depth: 0 for an ordinary row.
    pub(crate) fn depth(&self) -> usize {
        self.levels.len()
    }
}

/// One entry of the agents panel: an agent, or (grouped by space) the
/// name of the space whose agents follow, as the Herdr app's grouped
/// agents list heads each group.
pub(crate) enum PanelRow {
    /// A space header; `gap` puts a blank line above every group but the first.
    Space {
        label: String,
        workspace_id: String,
        gap: bool,
        /// The space's agents are folded away.
        collapsed: bool,
        /// The space is collapsed and holds the focused agent.
        contains_focused: bool,
    },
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
        gap: bool,
        contains_focused: bool,
    },
    IdleHeader {
        count: usize,
        expanded: bool,
        gap: bool,
        contains_focused: bool,
    },
}

impl PanelRow {
    pub(super) fn lines(&self) -> usize {
        match self {
            PanelRow::Space { gap, .. }
            | PanelRow::PinnedHeader { gap, .. }
            | PanelRow::IdleHeader { gap, .. } => 1 + usize::from(*gap),
            PanelRow::Agent(row) if row.compact => 1,
            PanelRow::Agent(row) => row.rows.len(),
            PanelRow::HelperSummary { .. } => 1,
        }
    }

    pub(crate) fn encloses_focused(&self) -> bool {
        match self {
            PanelRow::Space {
                contains_focused, ..
            }
            | PanelRow::PinnedHeader {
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
            PanelRow::Space {
                collapsed: false,
                ..
            } | PanelRow::PinnedHeader { expanded: true, .. }
                | PanelRow::IdleHeader { expanded: true, .. }
        )
    }
}

/// The panel's entries. With `agent_panel_space_headers` on, sorted by
/// space and not filtered to a view, a header with the space's name opens
/// each run of that space's agents, and a space in `folded` keeps only
/// its header. Otherwise the list stays flat: the reference's space order
/// has no headers, and by priority one space's agents are spread.
///
/// With worker nesting on, a panel sorted by space and not filtered also
/// nests a worker's row under its parent's, headers or not
/// (`agent_panel_nests_workers`).
#[cfg(test)]
pub(crate) fn panel_rows(
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    folded: &std::collections::HashSet<String>,
) -> Vec<PanelRow> {
    panel_rows_with_folds(snapshot, config, &AgentFolds::from_local(folded))
}

pub(crate) fn panel_rows_with_folds(
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    folds: &AgentFolds<'_>,
) -> Vec<PanelRow> {
    let ordered = ordered_agent_pane_ids(snapshot, config.agent_panel_sort);
    let mut items = Vec::with_capacity(ordered.len());
    for pane_id in &ordered {
        let Some(agent) = snapshot
            .agents
            .iter()
            .find(|agent| agent.pane_id == *pane_id)
        else {
            continue;
        };
        let Some(row) = agent_row(snapshot, pane_id, config, None) else {
            continue;
        };
        let space_label = snapshot
            .workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == agent.workspace_id)
            .map(|workspace| workspace.label.as_str());
        items.push((
            FoldInput {
                endpoint_id: ClientEndpointId::Local,
                workspace_id: agent.workspace_id.as_str(),
                space_label,
                pane_id: agent.pane_id.as_str(),
                parent: agent.parent.as_deref(),
                status: agent.agent_status,
                focused: agent.focused,
            },
            Some(row),
        ));
    }
    let inputs = items
        .iter()
        .map(|(input, _)| input.clone())
        .collect::<Vec<_>>();
    let folded = fold_panel_entries(&inputs, snapshot.agent_view_label.as_deref(), config, folds);
    let mut rows_by_idx = items.into_iter().map(|(_, row)| row).collect::<Vec<_>>();
    folded
        .into_iter()
        .filter_map(|entry| match entry {
            FoldedEntry::Space {
                workspace_id,
                label,
                gap,
                collapsed,
                contains_focused,
                ..
            } => Some(PanelRow::Space {
                label,
                workspace_id,
                gap,
                collapsed,
                contains_focused,
            }),
            FoldedEntry::Agent {
                input_index,
                levels,
                parent_toggle,
                hides_focused,
            } => {
                let mut row = rows_by_idx[input_index].take()?;
                row.levels = levels;
                row.parent_toggle = parent_toggle;
                row.hides_focused = hides_focused;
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
                gap,
                contains_focused,
            } => Some(PanelRow::PinnedHeader {
                count,
                expanded,
                gap,
                contains_focused,
            }),
            FoldedEntry::IdleHeader {
                count,
                expanded,
                gap,
                contains_focused,
            } => Some(PanelRow::IdleHeader {
                count,
                expanded,
                gap,
                contains_focused,
            }),
        })
        .collect()
}

/// A space header: a fold chevron and the space's name, dim, on the
/// panel's last line of the entry (the first line is the blank gap when
/// there is one). Returns the label line's rect, or `None` when the entry
/// was cut off before it.
pub(super) fn render_space_header(
    buffer: &mut Buffer,
    rect: Rect,
    (label, collapsed): (&str, bool),
    gap: bool,
    config: &super::ClientShellConfig,
) -> Option<Rect> {
    let y = rect.y + u16::from(gap);
    if y >= rect.bottom() {
        return None;
    }
    let style = Style::default()
        .fg(config.palette.overlay0)
        .add_modifier(Modifier::DIM);
    let chevron = if collapsed { '▸' } else { '▾' };
    put_text(
        buffer,
        rect.x,
        y,
        rect.width,
        &format!(" {chevron} {label}"),
        style,
    );
    Some(Rect::new(rect.x, y, rect.width, 1))
}

pub(crate) fn agent_row(
    snapshot: &ClientShellSnapshot,
    pane_id: &str,
    config: &super::ClientShellConfig,
    machine: Option<&str>,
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
            status_message: agent.status_msg.as_deref(),
            tokens: &tokens,
        },
        state_text,
    );
    Some(AgentRow {
        pane_id: agent.pane_id.clone(),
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
