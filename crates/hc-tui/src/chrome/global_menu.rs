// Derived from herdr src/client/shell/global_menu.rs and
// src/client/shell/overlays.rs::render_global_menu (Apache-2.0).
//
//! The sidebar footer's `menu` launcher and the global command menu it
//! opens: the reference's item set, ordering, geometry and highlight
//! styles. Every row is reachable from the keybinds it names, so the
//! menu adds a pointer path, never a second implementation.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

use super::palette::Palette;
use super::popup_frame::{
    PopupChrome, contrast, overlay_bg, paint_frame_clipped, wrap_border_in_host,
};
use super::render::{display_width, put_text};

/// What a row runs. Bindings dispatch through `App::on_action`, exactly
/// like their keyboard binding does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GlobalMenuAction {
    Settings,
    Keybinds,
    ReloadConfig,
    WhatsNew,
    TogglePinAgent,
    TogglePinnedAgents,
    Detach,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GlobalMenuItem {
    pub label: &'static str,
    pub action: GlobalMenuAction,
}

/// The open menu — only the highlight; the items derive from live state
/// on every draw, like the reference's `global_menu_items`.
#[derive(Debug, Default)]
pub(crate) struct GlobalMenu {
    pub highlighted: usize,
}

/// The reference's rows. The update row exists only while it has
/// something to show: an offered update, else the running version's
/// cached notes, and pinned-agent actions only appear when enabled.
pub(crate) fn items_for_shell(
    update_ready: bool,
    notes_available: bool,
    pinned_agents: bool,
    focused_agent_pinned: bool,
) -> Vec<GlobalMenuItem> {
    let item = |label, action| GlobalMenuItem { label, action };
    let mut items = vec![
        item("settings", GlobalMenuAction::Settings),
        item("keybinds", GlobalMenuAction::Keybinds),
        item("reload config", GlobalMenuAction::ReloadConfig),
    ];
    if update_ready || notes_available {
        items.push(item(
            if update_ready {
                "update ready"
            } else {
                "what's new"
            },
            GlobalMenuAction::WhatsNew,
        ));
    }
    if pinned_agents {
        items.push(item(
            if focused_agent_pinned {
                "unpin agent"
            } else {
                "pin agent"
            },
            GlobalMenuAction::TogglePinAgent,
        ));
        items.push(item(
            "toggle pinned agents",
            GlobalMenuAction::TogglePinnedAgents,
        ));
    }
    items.push(item("detach", GlobalMenuAction::Detach));
    items
}

/// Row hit areas of the open menu, filled while drawing.
pub(crate) struct GlobalMenuRender {
    /// The painted outer popup rectangle, including the gutter.
    pub area: Rect,
    pub rows: Vec<(Rect, usize)>,
}

/// Draws the menu above the launcher, right-aligned with it — the
/// reference's geometry — as a menu-chrome popup.
pub(crate) fn render(
    buffer: &mut Buffer,
    launcher: Rect,
    highlighted: usize,
    items: &[GlobalMenuItem],
    palette: &Palette,
    shadow: bool,
) -> Option<GlobalMenuRender> {
    let screen = buffer.area;
    // The menu chrome spends one cell of padding on each side beside
    // the two border columns, so a row needs its text plus four cells.
    let width = items
        .iter()
        .map(|item| {
            let text = display_width(item.label)
                + u16::from(item.action == GlobalMenuAction::WhatsNew) * 2;
            text + 1 // the leading space
        })
        .max()
        .unwrap_or(4)
        .saturating_add(4)
        .min(screen.width.max(1));
    let height = (items.len() as u16)
        .saturating_add(2)
        .min(screen.height.max(1));
    let x = launcher
        .right()
        .saturating_sub(width)
        .min(screen.right().saturating_sub(width));
    let y = launcher.y.saturating_sub(height).max(screen.y);
    let rect = Rect::new(x, y, width, height);
    let geom = paint_frame_clipped(
        buffer,
        wrap_border_in_host(screen, rect, PopupChrome::Menu),
        screen,
        palette.accent,
        PopupChrome::Menu,
        palette,
        shadow,
    )?;
    let inner = geom.inner;
    let bg = overlay_bg(palette);
    let mut rows = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let row_y = inner.y.saturating_add(index as u16);
        if row_y >= inner.bottom() {
            break;
        }
        let row = Rect::new(inner.x, row_y, inner.width, 1);
        let row_highlighted = index == highlighted;
        let style = if row_highlighted {
            Style::default()
                .fg(contrast(palette))
                .bg(palette.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(palette.text).bg(bg)
        };
        buffer.set_style(row, style);
        if item.action == GlobalMenuAction::WhatsNew {
            let badge_style = if row_highlighted {
                style
            } else {
                Style::default()
                    .fg(palette.accent)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD)
            };
            put_text(buffer, row.x, row.y, row.width.min(2), " ●", badge_style);
            put_text(
                buffer,
                row.x.saturating_add(2),
                row.y,
                row.width.saturating_sub(2),
                &format!(" {}", item.label),
                style,
            );
        } else {
            put_text(
                buffer,
                row.x,
                row.y,
                row.width,
                &format!(" {}", item.label),
                style,
            );
        }
        rows.push((row, index));
    }
    Some(GlobalMenuRender {
        area: geom.outer,
        rows,
    })
}
