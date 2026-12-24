//! hc-tui only: `[ui] workspace_tab_rows` adds child rows under each
//! workspace in the expanded sidebar: one per tab, and one per visible agent
//! under a tab that holds two or more. The children count as extra height of
//! the workspace's entry, so scrolling still counts entries.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::render::{ShellHitMap, put_segment};
use super::snapshot::{
    ClientEndpointId, ClientShellAgent, ClientShellSnapshot, ClientShellWorkspace,
};
use super::status::{AgentStatus, status_color, status_icon};
use super::workspace::WorkspaceEntry;

/// What a click on a child row focuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WorkspaceChild {
    Tab {
        workspace_id: String,
        tab_id: String,
    },
    Agent {
        pane_id: String,
    },
    /// The `+N more` row of a list cut to fit: focuses the workspace.
    More {
        workspace_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChildRow {
    pub target: WorkspaceChild,
    pub label: String,
    pub status: AgentStatus,
    /// The workspace's active tab, drawn bold.
    pub active: bool,
    /// Last row at its level among the rows shown.
    pub last: bool,
    /// For an agent row: its tab is the last tab row shown.
    pub parent_last: bool,
    /// The focused place inside the workspace: the focused pane's agent
    /// row when its tab lists agents, else the active tab's row. Only the
    /// workspace the user is in draws it highlighted (`ChildArea::highlight`).
    pub focused: bool,
}

impl ChildRow {
    fn depth(&self) -> u8 {
        u8::from(matches!(self.target, WorkspaceChild::Agent { .. }))
    }
}

/// The name of an agent row. Sub-rows only appear for tabs with two or more
/// agents, which are often the same app, so the pane's own name and the
/// agent's title come before the app name.
fn agent_label(agent: &ClientShellAgent) -> String {
    let non_empty = |value: &Option<String>| {
        value
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
    };
    non_empty(&agent.name)
        .or_else(|| non_empty(&agent.title))
        .or_else(|| non_empty(&agent.display_agent))
        .or_else(|| non_empty(&agent.agent))
        .unwrap_or_else(|| agent.pane_id.clone())
}

/// Every child row of `workspace`, uncut. Empty unless the workspace has two
/// or more tabs or a tab with two or more visible agents. Hidden worker popups
/// get no row; they still count in their tab's status.
pub(crate) fn child_rows(
    snapshot: &ClientShellSnapshot,
    workspace: &ClientShellWorkspace,
) -> Vec<ChildRow> {
    let tabs = snapshot
        .tabs
        .iter()
        .filter(|tab| tab.workspace_id == workspace.workspace_id)
        .collect::<Vec<_>>();
    let agents_of = |tab_id: &str| {
        snapshot
            .agents
            .iter()
            .filter(|agent| {
                agent.tab_id == tab_id
                    && agent.workspace_id == workspace.workspace_id
                    && !agent.worker_popup
            })
            .collect::<Vec<_>>()
    };
    let show = tabs.len() >= 2 || tabs.iter().any(|tab| agents_of(&tab.tab_id).len() >= 2);
    if !show {
        return Vec::new();
    }
    let mut rows = Vec::new();
    for tab in tabs {
        let agents = agents_of(&tab.tab_id);
        let listed = agents.len() >= 2;
        let active = tab.tab_id == workspace.active_tab_id;
        rows.push(ChildRow {
            target: WorkspaceChild::Tab {
                workspace_id: workspace.workspace_id.clone(),
                tab_id: tab.tab_id.clone(),
            },
            label: tab.label.clone(),
            status: tab.agent_status,
            active,
            last: false,
            parent_last: false,
            focused: active && !(listed && agents.iter().any(|agent| agent.focused)),
        });
        if listed {
            rows.extend(agents.into_iter().map(|agent| ChildRow {
                target: WorkspaceChild::Agent {
                    pane_id: agent.pane_id.clone(),
                },
                label: agent_label(agent),
                status: agent.agent_status,
                active: false,
                last: false,
                parent_last: false,
                focused: agent.focused,
            }));
        }
    }
    rows
}

/// The child rows an entry shows, cut so the whole entry fits
/// `body_height` (the sidebar body, less the machine heading in the
/// machines tree): at most `body_height - own` rows, the last of them
/// `+N more` when rows were cut. Empty while the setting is off.
fn entry_children(
    config: &super::ClientShellConfig,
    snapshot: &ClientShellSnapshot,
    workspace: &ClientShellWorkspace,
    own: u16,
    body_height: u16,
) -> Vec<ChildRow> {
    if !config.workspace_tab_rows {
        return Vec::new();
    }
    fit_children(
        child_rows(snapshot, workspace),
        &workspace.workspace_id,
        usize::from(body_height.saturating_sub(own)),
    )
}

pub(crate) fn fit_children(
    mut rows: Vec<ChildRow>,
    workspace_id: &str,
    budget: usize,
) -> Vec<ChildRow> {
    if rows.len() > budget {
        let kept = budget.saturating_sub(1);
        let hidden = rows.len() - kept;
        rows.truncate(kept);
        if budget > 0 {
            rows.push(ChildRow {
                target: WorkspaceChild::More {
                    workspace_id: workspace_id.to_owned(),
                },
                label: format!("+{hidden} more"),
                status: AgentStatus::Unknown,
                active: false,
                last: false,
                parent_last: false,
                focused: false,
            });
        }
    }
    for index in 0..rows.len() {
        let depth = rows[index].depth();
        rows[index].last = if depth == 0 {
            !rows[index + 1..].iter().any(|row| row.depth() == 0)
        } else {
            rows.get(index + 1).is_none_or(|next| next.depth() == 0)
        };
    }
    let mut tab_last = false;
    for row in &mut rows {
        if row.depth() == 0 {
            tab_last = row.last;
        } else {
            row.parent_last = tab_last;
        }
    }
    rows
}

/// The height of a workspace entry with `own` rows of its own, and the child
/// rows it shows below them. Every entry-height computation goes through
/// here so hit rects never drift; the height is `own` while the setting is
/// off.
pub(crate) fn entry_height(
    config: &super::ClientShellConfig,
    snapshot: &ClientShellSnapshot,
    workspace: &ClientShellWorkspace,
    own: u16,
    body_height: u16,
) -> (u16, Vec<ChildRow>) {
    let children = entry_children(config, snapshot, workspace, own, body_height);
    let height = own.saturating_add(children.len().min(u16::MAX as usize) as u16);
    (height, children)
}

/// Whether one of the `children` shown takes the workspace's focus
/// highlight: then the workspace's own rows draw without it.
pub(crate) fn child_takes_focus(children: &[ChildRow]) -> bool {
    children.iter().any(|row| row.focused)
}

/// The workspace's own rows the children go below: `draw` is the area those
/// rows were drawn in, `hit` their clickable rect.
pub(crate) struct ChildArea<'a> {
    pub draw: Rect,
    pub hit: Rect,
    pub entry: &'a WorkspaceEntry,
    pub endpoint_id: &'a ClientEndpointId,
    /// An endpoint that is not online dims its rows like its workspaces.
    pub dim: bool,
    /// A linked worktree is listed right below this workspace: its rows
    /// keep a rail at the worktree connectors' column, so the worktree
    /// reads as a sibling of the workspace's rows, not of its tabs.
    pub rail: bool,
    /// The focus background, set only for the workspace the user is in:
    /// its focused child row draws it across the draw area's width.
    pub highlight: Option<ratatui::style::Color>,
}

/// Draw `children` one per row below the workspace's own rows, which the
/// caller fitted in the body with `entry_height`, and record their hits.
pub(crate) fn draw_children(
    buffer: &mut Buffer,
    hits: &mut ShellHitMap,
    children: &[ChildRow],
    area: ChildArea<'_>,
    config: &super::ClientShellConfig,
) {
    let palette = &config.palette;
    let connector = Style::default().fg(palette.overlay0);
    let right = area.draw.right().saturating_sub(1);
    for (index, row) in children.iter().enumerate() {
        let y = area.draw.bottom().saturating_add(index as u16);
        let mut x = area.draw.x;
        if area.entry.indented {
            let rail = if area.entry.last_child {
                "        "
            } else {
                "   │    "
            };
            x = put_segment(buffer, x, y, right, rail, connector);
        } else {
            x = x.saturating_add(3);
            if area.rail {
                x = put_segment(buffer, x, y, right, "│ ", connector);
            }
        }
        let branch = if row.last { "└ " } else { "├ " };
        let prefix = match row.depth() {
            0 => branch.to_owned(),
            _ => format!("{}{branch}", if row.parent_last { "  " } else { "│ " }),
        };
        x = put_segment(buffer, x, y, right, &prefix, connector);
        if matches!(row.target, WorkspaceChild::More { .. }) {
            put_segment(buffer, x, y, right, &row.label, connector);
        } else {
            let icon = status_icon(row.status, config.status_indicators);
            let icon_style = Style::default().fg(status_color(row.status, palette));
            x = put_segment(buffer, x, y, right, icon, icon_style);
            x = put_segment(buffer, x, y, right, " ", Style::default());
            let style = if row.active {
                Style::default()
                    .fg(palette.text)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(palette.subtext0)
            };
            put_segment(buffer, x, y, right, &row.label, style);
        }
        if let (true, Some(background)) = (row.focused, area.highlight) {
            buffer.set_style(
                Rect::new(area.draw.x, y, area.draw.width, 1),
                Style::default().bg(background),
            );
        }
        let hit = Rect::new(area.hit.x, y, area.hit.width, 1);
        if area.dim {
            buffer.set_style(
                hit,
                Style::default()
                    .fg(palette.overlay0)
                    .add_modifier(Modifier::DIM),
            );
        }
        hits.extra
            .workspace_children
            .push((hit, area.endpoint_id.clone(), row.target.clone()));
    }
}

#[cfg(test)]
#[path = "sidebar_tab_rows_tests.rs"]
mod tests;
