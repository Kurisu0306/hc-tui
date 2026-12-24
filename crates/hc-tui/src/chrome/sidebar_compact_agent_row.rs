//! Compact single-line agent row renderer and snapshot metadata lookup.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::agent_rows::AgentRow;
use super::render::{put_segment, put_text};
use super::sidebar_compact::{
    CompactRenderContext, agent_elapsed_age, apply_square_bg, apply_square_bg_except,
    apply_stale_style_except, compact_helper_toggle_rect,
};
use super::snapshot::{ClientEndpointId, ClientShellSnapshot};
use super::space_marks::{render_space_mark_cell, space_identity_mark};
use super::status::{status_color, status_icon};
use super::text::{display_width, truncate_end};
use crate::config::SpaceIdentityMarkStyle;

/// Compact single-line workspace metadata needed by the agent row renderer.
pub(super) struct CompactAgentMeta<'a> {
    pub workspace_id: &'a str,
    pub workspace_label: &'a str,
    pub tab_label: Option<&'a str>,
    pub worker_name: Option<&'a str>,
    /// The agent's reported status message; drawn last, only with
    /// `ui.agent_row_status_message`.
    pub status_msg: Option<&'a str>,
}

/// Extract compact agent metadata directly from snapshot workspace/tab/agent state.
pub(super) fn snapshot_agent_meta<'a>(
    snapshot: &'a ClientShellSnapshot,
    pane_id: &str,
) -> Option<CompactAgentMeta<'a>> {
    let agent = snapshot
        .agents
        .iter()
        .find(|candidate| candidate.pane_id == pane_id)?;
    let workspace = snapshot
        .workspaces
        .iter()
        .find(|candidate| candidate.workspace_id == agent.workspace_id)?;
    let tab = snapshot
        .tabs
        .iter()
        .find(|candidate| candidate.tab_id == agent.tab_id);
    let tab_count = snapshot
        .tabs
        .iter()
        .filter(|candidate| candidate.workspace_id == agent.workspace_id)
        .count();
    let tab_label = tab
        .filter(|candidate| tab_count > 1 || candidate.custom_label)
        .map(|candidate| candidate.label.as_str());
    let worker_name = if agent.worker_popup {
        Some(
            agent
                .name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(&agent.pane_id),
        )
    } else {
        None
    };
    Some(CompactAgentMeta {
        workspace_id: &workspace.workspace_id,
        workspace_label: &workspace.label,
        tab_label,
        worker_name,
        status_msg: agent.status_msg.as_deref(),
    })
}

/// Render a 1-row compact agent entry and return its helper toggle rect if shown.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_compact_agent_row(
    buffer: &mut Buffer,
    rect: Rect,
    row: &AgentRow,
    endpoint_id: &ClientEndpointId,
    meta: CompactAgentMeta<'_>,
    machine_label: Option<&str>,
    stale: bool,
    config: &super::ClientShellConfig,
    compact: CompactRenderContext<'_>,
) -> Option<Rect> {
    if rect.is_empty() {
        return None;
    }

    let palette = &config.palette;
    let background = row.focused.then_some(palette.active_row_bg);
    let secondary_style = Style::default().fg(palette.overlay0);
    let primary_style = Style::default()
        .fg(if row.focused {
            palette.text
        } else {
            palette.subtext0
        })
        .add_modifier(Modifier::BOLD);

    let icon = status_icon(row.status, config.status_indicators);
    let icon_w = display_width(icon) as u16;
    if rect.width < icon_w {
        if stale {
            buffer.set_style(
                rect,
                Style::default()
                    .fg(palette.overlay0)
                    .add_modifier(Modifier::DIM),
            );
        }
        apply_square_bg(buffer, rect, background);
        return None;
    }

    let dot_x = rect.right().saturating_sub(icon_w);
    put_text(
        buffer,
        dot_x,
        rect.y,
        icon_w,
        icon,
        Style::default().fg(status_color(row.status, palette)),
    );

    let toggle_rect = row
        .parent_toggle
        .and_then(|_| compact_helper_toggle_rect(rect, icon_w));
    if let (Some(toggle), Some(expanded)) = (toggle_rect, row.parent_toggle) {
        put_text(
            buffer,
            toggle.x,
            toggle.y,
            1,
            if expanded { "▾" } else { "▸" },
            secondary_style,
        );
    }

    let right_anchor = toggle_rect.map_or(dot_x, |toggle| toggle.x);
    let tree = if meta.worker_name.is_some() && !row.levels.is_empty() {
        super::agent_nesting::tree_lines(&row.levels, true)
    } else {
        String::new()
    };
    let tree_w = display_width(&tree) as u16;
    let base_text_start = rect.x.saturating_add(1).saturating_add(tree_w);

    let mark_style = config.effective_space_identity_marks();
    let show_mark = (meta.worker_name.is_none() || row.levels.is_empty())
        && right_anchor
            .saturating_sub(1)
            .saturating_sub(base_text_start)
            >= 3;
    let mark = show_mark
        .then(|| space_identity_mark(meta.workspace_label, meta.workspace_id, mark_style, palette))
        .flatten();
    let mut letter_cell = None;
    let text_start = if let Some(mark) = mark {
        render_space_mark_cell(
            buffer,
            base_text_start,
            rect.y,
            mark,
            mark_style,
            stale,
            palette,
        );
        put_segment(
            buffer,
            base_text_start.saturating_add(1),
            rect.y,
            right_anchor.saturating_sub(1),
            " ",
            Style::default(),
        );
        if mark_style == SpaceIdentityMarkStyle::Letter {
            letter_cell = Some((base_text_start, rect.y));
        }
        base_text_start.saturating_add(2)
    } else {
        base_text_start
    };

    let age = agent_elapsed_age(compact, endpoint_id, &row.pane_id);
    let age_x = age.as_deref().and_then(|age_text| {
        let age_w = display_width(age_text) as u16;
        let candidate_x = right_anchor.saturating_sub(age_w.saturating_add(1));
        let remaining = candidate_x.saturating_sub(1).saturating_sub(text_start);
        (remaining >= 4).then_some((candidate_x, age_w, age_text))
    });

    let left_end = if let Some((x, width, text)) = age_x {
        put_text(buffer, x, rect.y, width, text, secondary_style);
        x.saturating_sub(1)
    } else {
        right_anchor.saturating_sub(1)
    };

    if !tree.is_empty() {
        put_segment(
            buffer,
            rect.x.saturating_add(1),
            rect.y,
            left_end,
            &tree,
            secondary_style,
        );
    }

    let avail = left_end.saturating_sub(text_start) as usize;
    if avail > 0 {
        if let Some(worker_name) = meta.worker_name {
            let shown = truncate_end(worker_name, avail);
            put_segment(buffer, text_start, rect.y, left_end, &shown, primary_style);
        } else {
            let shown_ws = truncate_end(meta.workspace_label, avail);
            let mut cursor = put_segment(
                buffer,
                text_start,
                rect.y,
                left_end,
                &shown_ws,
                primary_style,
            );
            let status_msg = meta.status_msg.filter(|_| config.agent_row_status_message);
            for extra in [meta.tab_label, machine_label, status_msg]
                .into_iter()
                .flatten()
            {
                let rem = left_end.saturating_sub(cursor) as usize;
                if rem <= 3 {
                    break;
                }
                let segment = format!(" · {extra}");
                let shown = truncate_end(&segment, rem);
                if display_width(&shown) <= 3 {
                    break;
                }
                cursor = put_segment(buffer, cursor, rect.y, left_end, &shown, secondary_style);
            }
        }
    }

    if stale {
        apply_stale_style_except(buffer, rect, palette, letter_cell);
    }
    apply_square_bg_except(buffer, rect, background, letter_cell);
    toggle_rect
}
