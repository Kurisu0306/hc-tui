//! Shared pure compact sidebar geometry, elapsed age formatting, and panel
//! counts used by single-endpoint and multi-endpoint sidebars.

use std::collections::HashMap;
use std::time::Instant;

use ratatui::layout::Rect;

use crate::config::AgentPanelSortConfig;

use super::snapshot::{ClientEndpointId, ClientShellEndpoint, ClientShellSnapshot};
use super::spans::sidebar_section_heights;

/// Key for looking up client-observed status transition times: `(endpoint_id, pane_id)`.
pub(crate) type StatusSinceKey = (ClientEndpointId, String);

/// Frame-level compact render context passed from `App::draw` into shell chrome.
#[derive(Clone, Copy, Default)]
pub(crate) struct CompactRenderContext<'a> {
    pub status_since: Option<&'a HashMap<StatusSinceKey, Instant>>,
    pub now: Option<Instant>,
}

impl<'a> CompactRenderContext<'a> {
    pub(crate) const fn empty() -> Self {
        Self {
            status_since: None,
            now: None,
        }
    }
}

/// Partition of a compact sidebar area into 1-cell divider, optional top
/// search bar, spaces/machines section, agents detail section, and footer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CompactSidebarGeometry {
    pub divider: Rect,
    pub top_bar: Option<Rect>,
    pub workspace_area: Rect,
    pub detail_area: Rect,
    pub section_divider: Rect,
    pub footer: Option<Rect>,
}

/// Compute the `(origin_y, span)` vertical band for the compact workspace and
/// detail sections inside an outer `(y, height)` rect, returning `None` when
/// zero section rows remain after the search bar (when active) and 1-row footer.
pub(crate) fn compact_sections_band(y: u16, height: u16, search_bar: bool) -> Option<(u16, u16)> {
    let top_rows = u16::from(search_bar && height > 1);
    let footer_rows = 1u16;
    let span = height.saturating_sub(top_rows + footer_rows);
    (span > 0).then_some((y.saturating_add(top_rows), span))
}

/// Compute non-overlapping compact sidebar rects for `area`.
///
/// The rightmost column forms the 1-cell `divider`. When `search_bar` is `true`
/// and content height > 1, row 0 becomes `top_bar`. The bottom row forms the
/// dedicated `footer`, and any remaining middle span splits between
/// `workspace_area` and `detail_area` via [`sidebar_section_heights`].
pub(crate) fn compact_sidebar_geometry(
    area: Rect,
    search_bar: bool,
    split_ratio: f32,
) -> CompactSidebarGeometry {
    if area.is_empty() {
        return CompactSidebarGeometry {
            divider: Rect::default(),
            top_bar: None,
            workspace_area: Rect::default(),
            detail_area: Rect::default(),
            section_divider: Rect::default(),
            footer: None,
        };
    }

    let divider = Rect::new(area.right().saturating_sub(1), area.y, 1, area.height);
    let content = Rect::new(area.x, area.y, area.width.saturating_sub(1), area.height);
    if content.is_empty() {
        return CompactSidebarGeometry {
            divider,
            top_bar: None,
            workspace_area: Rect::default(),
            detail_area: Rect::default(),
            section_divider: Rect::default(),
            footer: None,
        };
    }

    let has_top_bar = search_bar && content.height > 1;
    let top_bar = has_top_bar.then(|| Rect::new(content.x, content.y, content.width, 1));
    let footer_rows = 1u16;
    let footer = Some(Rect::new(
        content.x,
        content.bottom().saturating_sub(footer_rows),
        content.width,
        footer_rows,
    ));

    let (sections_y, sections_height) =
        compact_sections_band(content.y, content.height, search_bar).unwrap_or((content.y, 0));
    let (workspace_height, detail_height) = sidebar_section_heights(sections_height, split_ratio);

    let workspace_area = if workspace_height == 0 {
        Rect::default()
    } else {
        Rect::new(content.x, sections_y, content.width, workspace_height)
    };
    let detail_area = if detail_height == 0 {
        Rect::default()
    } else {
        Rect::new(
            content.x,
            sections_y.saturating_add(workspace_height),
            content.width,
            detail_height,
        )
    };
    let section_divider = if sections_height < 6 {
        Rect::default()
    } else {
        Rect::new(
            content.x,
            sections_y.saturating_add(workspace_height),
            content.width,
            1,
        )
    };

    CompactSidebarGeometry {
        divider,
        top_bar,
        workspace_area,
        detail_area,
        section_divider,
        footer,
    }
}

/// Convert a dragged divider `row` into a clamped `0.1..=0.9` section ratio.
///
/// In baseline mode, the vertical span is `(divider_y, divider_height)`. In
/// compact mode, [`compact_sections_band`] excludes the top search bar (when
/// active and height > 1) and the 1-row bottom footer, returning `None` when
/// no section rows remain.
pub(crate) fn sidebar_section_ratio_from_row(
    (divider_y, divider_height): (u16, u16),
    compact: bool,
    search_bar: bool,
    row: u16,
) -> Option<f32> {
    let (origin, span) = if compact {
        compact_sections_band(divider_y, divider_height, search_bar)?
    } else if divider_height == 0 {
        return None;
    } else {
        (divider_y, divider_height)
    };
    Some((row.saturating_sub(origin) as f32 / span as f32).clamp(0.1, 0.9))
}

/// Format elapsed seconds between two monotonic instants cleanly, returning
/// `None` if `now < since`.
pub(crate) fn format_elapsed_age(since: Instant, now: Instant) -> Option<String> {
    let secs = now.checked_duration_since(since)?.as_secs();
    Some(if secs < 60 {
        "<1m".to_owned()
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86_400)
    })
}

/// Look up and format the elapsed time since an agent's last status change.
pub(crate) fn agent_elapsed_age(
    compact: CompactRenderContext<'_>,
    endpoint_id: &ClientEndpointId,
    pane_id: &str,
) -> Option<String> {
    let status_since = compact.status_since?;
    let now = compact.now?;
    let since = status_since.get(&(endpoint_id.clone(), pane_id.to_owned()))?;
    format_elapsed_age(*since, now)
}

/// Compute the compact helper/worktree chevron cell (`dot_x - 2`) when width fits.
pub(crate) fn compact_helper_toggle_rect(rect: Rect, icon_width: u16) -> Option<Rect> {
    if rect.height == 0 || rect.width < icon_width.saturating_add(3) {
        return None;
    }
    let dot_x = rect.right().saturating_sub(icon_width);
    let chevron_x = dot_x.saturating_sub(2);
    Some(Rect::new(chevron_x, rect.y, 1, 1))
}

/// Count `(total, blocked)` agents in rendered scope for a single snapshot.
pub(crate) fn compact_snapshot_agent_counts(snapshot: &ClientShellSnapshot) -> (usize, usize) {
    let mut total = 0usize;
    let mut blocked = 0usize;
    for pane_id in super::agents::ordered_agent_pane_ids(snapshot, AgentPanelSortConfig::Spaces) {
        let Some(agent) = snapshot
            .agents
            .iter()
            .find(|agent| agent.pane_id == pane_id)
        else {
            continue;
        };
        if !snapshot
            .workspaces
            .iter()
            .any(|workspace| workspace.workspace_id == agent.workspace_id)
        {
            continue;
        }
        total += 1;
        if agent.agent_status.needs_attention() {
            blocked += 1;
        }
    }
    (total, blocked)
}

/// Count `(total, blocked)` agents across all endpoint snapshots in rendered scope.
pub(crate) fn compact_endpoint_agent_counts(endpoints: &[ClientShellEndpoint]) -> (usize, usize) {
    endpoints
        .iter()
        .filter_map(|endpoint| endpoint.snapshot.as_deref())
        .fold((0usize, 0usize), |(tot, blk), snapshot| {
            let (s_tot, s_blk) = compact_snapshot_agent_counts(snapshot);
            (tot + s_tot, blk + s_blk)
        })
}

/// Fill `rect` cells with a solid square background when specified.
pub(super) fn apply_square_bg(
    buffer: &mut ratatui::buffer::Buffer,
    rect: Rect,
    background: Option<ratatui::style::Color>,
) {
    apply_square_bg_except(buffer, rect, background, None);
}

/// Fill `rect` cells with `background`, skipping one optional `(x, y)` mark tile.
pub(super) fn apply_square_bg_except(
    buffer: &mut ratatui::buffer::Buffer,
    rect: Rect,
    background: Option<ratatui::style::Color>,
    skip: Option<(u16, u16)>,
) {
    let Some(color) = background else {
        return;
    };
    let bounded = rect.intersection(buffer.area);
    for y in bounded.y..bounded.bottom() {
        for x in bounded.x..bounded.right() {
            if skip == Some((x, y)) {
                continue;
            }
            buffer[(x, y)].set_bg(color);
        }
    }
}

/// Apply dimmed stale styling across `rect`, skipping one optional `(x, y)` mark tile.
pub(super) fn apply_stale_style_except(
    buffer: &mut ratatui::buffer::Buffer,
    rect: Rect,
    palette: &super::palette::Palette,
    skip: Option<(u16, u16)>,
) {
    let bounded = rect.intersection(buffer.area);
    let stale_style = ratatui::style::Style::default()
        .fg(palette.overlay0)
        .add_modifier(ratatui::style::Modifier::DIM);
    for y in bounded.y..bounded.bottom() {
        for x in bounded.x..bounded.right() {
            if skip == Some((x, y)) {
                continue;
            }
            buffer[(x, y)].set_style(stale_style);
        }
    }
}

#[cfg(test)]
#[path = "sidebar_compact_tests.rs"]
mod tests;
