//! Agent row buffer renderer (kept separate from row assembly to keep module
//! sizes focused).
use super::*;

/// Draws one agent row and reports whether it shows the agent's state age.
pub(crate) fn render_agent_row(
    buffer: &mut Buffer,
    rect: Rect,
    row: &AgentRow,
    config: &super::super::ClientShellConfig,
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
    // A folded parent's toggle, then the age, sit at the right edge of the
    // first line; the age only where the text beside it keeps a readable width.
    let toggle_rect = row
        .parent_toggle
        .and_then(|expanded| Some((helper_toggle_rect(rect)?, expanded)));
    let toggle_width = toggle_rect.map_or(0, |(toggle, _)| toggle.width);
    let first_indent = 1 + super::super::agent_nesting::tree_lines(&row.levels, true)
        .chars()
        .count() as u16;
    let age = row.age.as_deref().filter(|age| {
        let reserved = display_width(age) + 1 + toggle_width;
        rect.height > 0
            && rect.width >= first_indent + reserved + super::super::agent_age::AGE_MIN_TEXT_WIDTH
    });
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
        let reserved = if index == 0 {
            toggle_width + age.map_or(0, |age| display_width(age) + 1)
        } else {
            0
        };
        spans.extend(resolved_token_spans(
            tokens,
            icon,
            status_style,
            name_style,
            secondary,
            if index == 0 { title_style } else { secondary },
            palette,
            rect.width
                .saturating_sub(indent as u16)
                .saturating_sub(reserved) as usize,
        ));
        Paragraph::new(Line::from(spans)).style(row_style).render(
            Rect::new(rect.x, rect.y + index as u16, rect.width, 1),
            buffer,
        );
    }
    if let Some((toggle, expanded)) = toggle_rect {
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
    if let Some(age) = age {
        let width = display_width(age);
        put_text(
            buffer,
            rect.right().saturating_sub(toggle_width + width),
            rect.y,
            width,
            age,
            secondary,
        );
    }
    age.is_some()
}

pub(super) fn sidebar_status_text(status: AgentStatus) -> &'static str {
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
