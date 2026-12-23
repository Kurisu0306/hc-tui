//! Agent row buffer renderer (kept separate from row assembly to keep module
//! sizes focused).
use super::*;

pub(crate) fn render_agent_row(
    buffer: &mut Buffer,
    rect: Rect,
    row: &AgentRow,
    config: &super::super::ClientShellConfig,
) {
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
    for (index, tokens) in rows.iter().take(rect.height as usize).enumerate() {
        // A nested row hangs under its parent's: the tree lines of its
        // levels come first, and the text starts where it would without them.
        let lines = super::super::agent_nesting::tree_lines(&row.levels, index == 0);
        let indent = 1 + lines.chars().count();
        let mut spans = vec![ratatui::text::Span::raw(" ")];
        if row.levels.is_empty() {
            // An ordinary row's indent stays unstyled, as before nesting.
            spans.push(ratatui::text::Span::raw(lines));
        } else {
            spans.push(ratatui::text::Span::styled(lines, secondary));
        }
        let toggle_rect = (index == 0 && row.parent_toggle.is_some())
            .then(|| helper_toggle_rect(rect))
            .flatten();
        let reserved = toggle_rect.map_or(0, |toggle| toggle.width);
        spans.extend(resolved_token_spans(
            tokens,
            icon,
            status_style,
            name_style,
            secondary,
            secondary,
            palette,
            rect.width
                .saturating_sub(indent as u16)
                .saturating_sub(reserved) as usize,
        ));
        Paragraph::new(Line::from(spans)).style(row_style).render(
            Rect::new(rect.x, rect.y + index as u16, rect.width, 1),
            buffer,
        );
        if let (Some(toggle), Some(expanded)) = (toggle_rect, row.parent_toggle) {
            let chevron = if expanded { " ▾" } else { " ▸" };
            put_text(
                buffer,
                toggle.x,
                toggle.y,
                toggle.width,
                chevron,
                row_style.fg(palette.overlay0),
            );
        }
    }
}

pub(super) fn sidebar_status_text(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Blocked => "blocked",
        AgentStatus::Error => "error",
        AgentStatus::Done => "done",
        AgentStatus::Working => "working",
        AgentStatus::Waiting => "waiting",
        AgentStatus::Idle | AgentStatus::Unknown => "idle",
    }
}
