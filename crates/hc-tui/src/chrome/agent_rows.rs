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
    pub label: String,
    /// The space name the header folds.
    pub space: String,
    /// The space's agents are folded away.
    pub collapsed: bool,
    /// Agents in the space, shown while they are folded away.
    pub agents: usize,
}

/// One entry of the agents panel: an agent, or (grouped by space) the
/// name of the space whose agents follow.
pub(crate) enum PanelRow {
    Space(SpaceHeader),
    Agent(AgentRow),
}

impl PanelRow {
    pub(super) fn lines(&self) -> usize {
        match self {
            PanelRow::Space(_) => 1,
            PanelRow::Agent(row) => row.rows.len(),
        }
    }

    /// The agent's status; `None` for a header.
    pub(super) fn status(&self) -> Option<AgentStatus> {
        match self {
            PanelRow::Space(_) => None,
            PanelRow::Agent(row) => Some(row.status),
        }
    }
}

/// The panel's entries for the machine `endpoint_id`. See `panel_rows_among`.
pub(crate) fn panel_rows(
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    endpoint_id: &ClientEndpointId,
    folds: AgentFolds<'_>,
) -> Vec<PanelRow> {
    let spaces = super::agent_filter::space_labels(snapshot);
    panel_rows_among(snapshot, config, endpoint_id, folds, &spaces)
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
    endpoint_id: &ClientEndpointId,
    folds: AgentFolds<'_>,
    spaces: &[(&ClientShellWorkspace, &str)],
) -> Vec<PanelRow> {
    let view_label = snapshot.agent_view_label.as_deref();
    let filter = folds
        .filter
        .and_then(|filter| filter.space_among(endpoint_id, spaces));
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
    let levels = if super::agent_folds::agent_panel_nests_workers(config, view_label) {
        grouped_levels(snapshot, &ordered)
    } else {
        vec![Vec::new(); ordered.len()]
    };
    let mut agents = ordered
        .into_iter()
        .zip(levels)
        .filter_map(|(pane_id, levels)| {
            let mut row = agent_row(snapshot, &pane_id, config, None)?;
            row.levels = levels;
            Some(row)
        })
        .collect::<Vec<_>>();
    let name =
        |row: &AgentRow| super::agent_filter::space_name(spaces, &row.workspace_id).to_owned();
    let starts = if filter.is_none() && super::agent_folds::agent_panel_grouped(config, view_label)
    {
        super::agent_groups::group_starts(agents.iter().map(name))
    } else {
        Vec::new()
    };
    if filter.is_some() || !starts.is_empty() {
        agents.iter_mut().for_each(AgentRow::drop_space_only_rows);
    }
    if starts.is_empty() {
        return agents.into_iter().map(PanelRow::Agent).collect();
    }
    let mut rows = Vec::with_capacity(agents.len() + 2);
    let mut collapsed = false;
    for (index, row) in agents.into_iter().enumerate() {
        if starts[index] {
            let space = name(&row);
            collapsed = folds.is_folded(endpoint_id, &space);
            rows.push(PanelRow::Space(SpaceHeader {
                label: space.clone(),
                space,
                collapsed,
                agents: 1 + starts[index + 1..]
                    .iter()
                    .take_while(|start| !**start)
                    .count(),
            }));
        }
        if !collapsed {
            rows.push(PanelRow::Agent(row));
        }
    }
    rows
}

/// The tree lines of each of `ordered` (pane ids in display order) under
/// the space it belongs to. A pane without an agent row or space would be
/// skipped by the panel, so it also breaks any nesting around it.
fn grouped_levels(snapshot: &ClientShellSnapshot, ordered: &[String]) -> Vec<Vec<bool>> {
    let rows = ordered
        .iter()
        .map(|pane_id| {
            let agent = snapshot
                .agents
                .iter()
                .find(|agent| agent.pane_id == *pane_id);
            (
                agent.map(|agent| agent.workspace_id.as_str()),
                pane_id.as_str(),
                agent.and_then(|agent| agent.parent.as_deref()),
            )
        })
        .collect::<Vec<_>>();
    super::agent_nesting::levels_by_group(&rows)
}

/// A space header: the space's name, and at the right edge the control that
/// folds its agents away, `▾`, or brings them back, with their count,
/// `3 ▸`. Returns the control's hit area; the rest of the header only names
/// its space.
pub(crate) fn render_space_header(
    buffer: &mut Buffer,
    rect: Rect,
    header: &SpaceHeader,
    config: &super::ClientShellConfig,
) -> Option<Rect> {
    if rect.is_empty() {
        return None;
    }
    let control = if header.collapsed {
        format!("{} ▸", header.agents)
    } else {
        "▾".to_owned()
    };
    let control_width = display_width(&control).saturating_add(1).min(rect.width);
    put_text(
        buffer,
        rect.x.saturating_add(1),
        rect.y,
        rect.width.saturating_sub(1 + control_width),
        &header.label,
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
            reason: agent.reason.as_deref(),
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
            tokens: &tokens,
        },
        state_text,
    );
    Some(AgentRow {
        pane_id: agent.pane_id.clone(),
        workspace_id: agent.workspace_id.clone(),
        age: agent
            .state_changed_at_ms
            .map(|changed_at| super::agent_age::age_label(changed_at, now_ms)),
        names_space: naming.workspace.is_none(),
        status: agent.agent_status,
        focused: agent.focused,
        rows,
        levels: Vec::new(),
    })
}

/// Draws one agent row and reports whether it shows the agent's state age.
pub(crate) fn render_agent_row(
    buffer: &mut Buffer,
    rect: Rect,
    row: &AgentRow,
    config: &super::ClientShellConfig,
) -> bool {
    let palette = &config.palette;
    let row_style = if row.focused {
        Style::default().bg(palette.active_row_bg)
    } else {
        Style::default()
    };
    let name_style = if row.focused {
        Style::default()
            .fg(palette.text)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(palette.subtext0)
            .add_modifier(Modifier::BOLD)
    };
    let status_style = Style::default().fg(status_color(row.status, palette));
    let secondary = Style::default().fg(palette.overlay0);
    // A title that leads the row is the agent's name in the list, so it stands out from the
    // line under it.
    let title_style = if row.focused {
        name_style
    } else {
        Style::default().fg(palette.subtext0)
    };
    let icon = (
        status_icon(row.status, config.status_indicators),
        Style::default().fg(status_color(row.status, palette)),
    );
    let rows = if row.rows.is_empty() {
        vec![vec![ResolvedToken {
            kind: ResolvedTokenKind::StateIcon,
            style: Default::default(),
        }]]
    } else {
        row.rows.clone()
    };
    // The age sits at the right edge of the first line, and only where the
    // text beside it keeps a readable width.
    let first_indent = 1 + super::agent_nesting::tree_lines(&row.levels, true)
        .chars()
        .count() as u16;
    let age = row.age.as_deref().filter(|age| {
        let reserved = display_width(age) + 1;
        rect.height > 0
            && rect.width >= first_indent + reserved + super::agent_age::AGE_MIN_TEXT_WIDTH
    });
    for (index, tokens) in rows.iter().take(rect.height as usize).enumerate() {
        // A nested row hangs under its parent's: the tree lines of its
        // levels come first, and the text starts where it would without them.
        let lines = super::agent_nesting::tree_lines(&row.levels, index == 0);
        let indent = 1 + lines.chars().count();
        let reserved = age
            .filter(|_| index == 0)
            .map_or(0, |age| display_width(age) + 1);
        let mut spans = vec![ratatui::text::Span::raw(" ")];
        if row.levels.is_empty() {
            // An ordinary row's indent stays unstyled, as before nesting.
            spans.push(ratatui::text::Span::raw(lines));
        } else {
            spans.push(ratatui::text::Span::styled(lines, secondary));
        }
        spans.extend(resolved_token_spans(
            tokens,
            icon,
            status_style,
            name_style,
            secondary,
            if index == 0 { title_style } else { secondary },
            palette,
            rect.width.saturating_sub(indent as u16 + reserved) as usize,
        ));
        Paragraph::new(Line::from(spans)).style(row_style).render(
            Rect::new(rect.x, rect.y + index as u16, rect.width, 1),
            buffer,
        );
    }
    if let Some(age) = age {
        let width = display_width(age);
        put_text(
            buffer,
            rect.right().saturating_sub(width),
            rect.y,
            width,
            age,
            secondary,
        );
    }
    age.is_some()
}

fn sidebar_status_text(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Blocked => "blocked",
        AgentStatus::Error => "error",
        AgentStatus::Done => "done",
        AgentStatus::Working => "working",
        AgentStatus::Waiting => "waiting",
        AgentStatus::Idle | AgentStatus::Unknown => "idle",
        AgentStatus::Hibernated => "hibernated",
    }
}
