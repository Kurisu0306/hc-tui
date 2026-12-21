//! Test fixture for the nested agents panel: the shared parent/worker tree
//! plus renderers that read the entries and cells a panel row draws.

use super::agents::AgentRow;
use crate::chrome::ClientShellConfig;
use crate::chrome::snapshot::ClientShellSnapshot;
use crate::config::{AgentPanelSortConfig, AgentSidebarToken};
use ratatui::{buffer::Buffer, layout::Rect};

pub(crate) use crate::test_workers::{NEST, plan_terminals, worker};

/// The shell config with worker nesting on, sorted as asked.
#[rustfmt::skip]
pub(crate) fn config(sort: AgentPanelSortConfig, headers: bool) -> ClientShellConfig {
    let mut shell = ClientShellConfig::from_config(&crate::config::Config::default(), None, None,
        std::path::PathBuf::new());
    shell.agent_panel_sort = sort;
    shell.agent_panel_space_headers = headers;
    shell.nest_worker_terminals = true;
    shell.fold_worker_helpers = false;
    shell
}

/// `config` with the agent rows replaced by one row of `tokens`.
#[rustfmt::skip]
pub(crate) fn config_with_row(sort: AgentPanelSortConfig, headers: bool, tokens: Vec<AgentSidebarToken>,
) -> ClientShellConfig {
    let mut shell = config(sort, headers);
    shell.agents.rows = vec![tokens];
    shell
}

/// The agent rows of the local panel, without its space headers.
#[rustfmt::skip]
pub(crate) fn agent_rows(snapshot: &ClientShellSnapshot, shell: &ClientShellConfig) -> Vec<AgentRow> {
    super::agents::panel_rows(snapshot, shell, &Default::default()).into_iter().filter_map(|row| match row {
            super::agents::PanelRow::Agent(row) => Some(row),
            super::agents::PanelRow::Space { .. }
            | super::agents::PanelRow::HelperSummary { .. }
            | super::agents::PanelRow::PinnedHeader { .. }
            | super::agents::PanelRow::IdleHeader { .. } => None, })
        .collect()
}

#[rustfmt::skip]
pub(crate) fn row<'a>(rows: &'a [AgentRow], pane_id: &str) -> &'a AgentRow {
    rows.iter().find(|row| row.pane_id == pane_id).unwrap_or_else(|| panic!("no row for {pane_id}"))
}

/// The local panel's entries as compact text: `[space]` for a header, `~`
/// for a gap before it, and `pane depth` for an agent.
#[rustfmt::skip]
pub(crate) fn entries(snapshot: &ClientShellSnapshot, shell: &ClientShellConfig) -> Vec<String> {
    super::agents::panel_rows(snapshot, shell, &Default::default()).into_iter().map(|row| match row {
            super::agents::PanelRow::Space { label, gap, .. } => {
                format!("{}[{label}]", if gap { "~" } else { "" })
            }
            super::agents::PanelRow::Agent(row) => format!("{} d{}", row.pane_id, row.depth()),
            super::agents::PanelRow::HelperSummary { hidden_count, .. } => {
                format!("+helpers:{hidden_count}")
            }
            super::agents::PanelRow::PinnedHeader { count, .. } => format!("[pinned {count}]"),
            super::agents::PanelRow::IdleHeader { count, .. } => format!("[idle {count}]"), }).collect()
}

/// `row` drawn in a `width`-wide buffer.
#[rustfmt::skip]
pub(crate) fn buffer(row: &AgentRow, shell: &ClientShellConfig, width: u16) -> Buffer {
    let height = row.rows.len().max(1) as u16;
    let mut buffer = Buffer::empty(Rect::new(0, 0, width, height));
    super::agents::render_agent_row(&mut buffer, Rect::new(0, 0, width, height), row, shell);
    buffer
}

/// The lines `row` draws in a `width`-wide panel, trailing blanks cut.
#[rustfmt::skip]
pub(crate) fn lines(row: &AgentRow, shell: &ClientShellConfig, width: u16) -> Vec<String> {
    let buffer = buffer(row, shell, width);
    (0..buffer.area.height).map(|y| { (0..width).map(|x| buffer[(x, y)].symbol()).collect::<String>().trim_end()
                .to_owned()
        }).collect()
}
