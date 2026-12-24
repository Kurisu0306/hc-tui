// Derived from herdr src/client/shell/worktree_overlays.rs (Apache-2.0).
//! Worktree overlay rendering (issue #129): the reference's create/open
//! popups through hc-tui's popup chrome. Geometry follows the reference
//! (68x12 create, 96-wide open with two-line checkout rows); colors and
//! borders follow hc-tui's other dialogs.

use super::dialogs::{button, contrast, row};
use super::palette::Palette;
use super::popup_frame::{PopupChrome, open_centered, overlay_bg};
use super::render::{display_width, put_right_text, put_text};
use super::text_editor::{self, TextEditor};
use super::worktree::{WorktreeCreate, WorktreeOpen, WorktreeOverlay};
use super::worktree_render_remove::render_remove;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

#[derive(Default)]
pub(crate) struct WorktreeRender {
    /// The painted outer popup rectangle, including the gutter.
    pub area: Rect,
    pub primary: Rect,
    pub cancel: Rect,
    /// The open overlay's filter row — a click focuses the search.
    pub search: Rect,
    pub rows: Vec<(Rect, usize)>,
    pub cursor: Option<super::help::CursorState>,
    /// The remove confirmation drew its whole content last frame: the
    /// checkout path, every warning and the buttons. Enter does not
    /// confirm a deletion the user could not read.
    pub confirm_visible: bool,
}

pub(crate) fn render_worktree_overlay_with_shadow(
    buf: &mut Buffer,
    overlay: &WorktreeOverlay,
    palette: &Palette,
    shadow: bool,
) -> Option<WorktreeRender> {
    match overlay {
        WorktreeOverlay::Create(create) => render_create(buf, create, palette, shadow),
        WorktreeOverlay::Open(open) => render_open(buf, open, palette, shadow),
        WorktreeOverlay::Remove(remove) => render_remove(buf, remove, palette, shadow),
    }
}

/// `put_text` on the popup's inner row `dy`; a row below the inner area
/// (a terminal shorter than the content) is skipped instead of painting
/// over the border or the host behind it.
pub(super) fn put_inner(buf: &mut Buffer, i: Rect, dy: u16, text: &str, style: Style) {
    if dy < i.height {
        put_text(buf, i.x, i.y + dy, i.width, text, style);
    }
}

fn render_create(
    buf: &mut Buffer,
    create: &WorktreeCreate,
    p: &Palette,
    shadow: bool,
) -> Option<WorktreeRender> {
    let geom = open_centered(
        buf,
        buf.area,
        66,
        10,
        4,
        4,
        p.accent,
        PopupChrome::Standard,
        p,
        shadow,
    )?;
    let i = geom.inner;
    let bg = overlay_bg(p);
    let field_bg = p.elevation().raised_on_overlay;
    let base = Style::default().bg(bg);
    put_inner(
        buf,
        i,
        0,
        "new worktree",
        base.fg(p.text).add_modifier(Modifier::BOLD),
    );
    put_inner(buf, i, 2, " branch", base.fg(p.overlay0));
    let input = Rect::new(i.x, i.y + 3, i.width, 1);
    let cursor = if i.height > 3 {
        buf.set_style(input, Style::default().fg(p.text).bg(field_bg));
        text_editor::render(
            buf,
            Rect::new(input.x + 1, input.y, input.width.saturating_sub(1), 1),
            &create.branch,
            Style::default().fg(p.text).bg(field_bg),
        )
    } else {
        None
    };
    put_inner(buf, i, 5, " checkout", base.fg(p.overlay0));
    put_inner(
        buf,
        i,
        6,
        &format!(" {}", create.checkout_path),
        base.fg(p.subtext0),
    );
    if create.creating {
        put_inner(buf, i, 8, " creating…", base.fg(p.accent));
    } else if let Some(error) = create.error.as_deref() {
        put_inner(buf, i, 8, &format!(" {error}"), base.fg(p.red));
    }
    let buttons = row(i, &[20, 12], 2, 9);
    let [primary, cancel] = buttons.as_slice() else {
        return None;
    };
    button(
        buf,
        *primary,
        " ↵ create and open ",
        Style::default()
            .fg(contrast(p))
            .bg(p.accent)
            .add_modifier(Modifier::BOLD),
    );
    button(
        buf,
        *cancel,
        " esc cancel ",
        Style::default()
            .fg(p.text)
            .bg(field_bg)
            .add_modifier(Modifier::BOLD),
    );
    Some(WorktreeRender {
        area: geom.outer,
        primary: *primary,
        cancel: *cancel,
        cursor: cursor.filter(|_| !create.creating),
        ..Default::default()
    })
}

fn render_open(
    buf: &mut Buffer,
    open: &WorktreeOpen,
    p: &Palette,
    shadow: bool,
) -> Option<WorktreeRender> {
    let height = (open.entries.len().saturating_mul(2) + 7).clamp(12, 26) as u16;
    let geom = open_centered(
        buf,
        buf.area,
        94,
        height - 2,
        4,
        4,
        p.accent,
        PopupChrome::Standard,
        p,
        shadow,
    )?;
    let i = geom.inner;
    let bg = overlay_bg(p);
    let base = Style::default().bg(bg);
    put_inner(
        buf,
        i,
        0,
        "open worktree",
        base.fg(p.text).add_modifier(Modifier::BOLD),
    );
    let search = Rect::new(i.x, i.y + 1, i.width, 1);
    let filtered = open.filtered_indices();
    let prompt = if open.search_focused {
        " / ".to_owned()
    } else if !open.query.is_empty() {
        format!(" / {}", open.query.as_str())
    } else {
        " / filter worktrees".to_owned()
    };
    // The search row is inner row 1: a terminal one row tall has none.
    let show_search = i.height > 1;
    if show_search {
        put_text(
            buf,
            search.x,
            search.y,
            search.width,
            &prompt,
            base.fg(if open.search_focused {
                p.text
            } else {
                p.overlay0
            }),
        );
    }
    let count = if filtered.len() == open.entries.len() {
        format!("{} checkouts", open.entries.len())
    } else {
        format!("{}/{} checkouts", filtered.len(), open.entries.len())
    };
    let cursor = if open.search_focused && show_search {
        text_editor::render(
            buf,
            Rect::new(
                search.x + 3,
                search.y,
                search.width.saturating_sub(4 + display_width(&count)),
                1,
            ),
            &open.query,
            Style::default().fg(p.text).bg(bg),
        )
    } else {
        None
    };
    if show_search {
        put_right_text(buf, search, search.y, &count, base.fg(p.overlay0));
    }
    put_inner(
        buf,
        i,
        2,
        &"─".repeat(i.width as usize),
        base.fg(p.surface1),
    );
    let body = Rect::new(i.x, i.y + 3, i.width, i.height.saturating_sub(6));
    // Rows need two inner lines; a shorter body shows none.
    let visible_count = (body.height / 2) as usize;
    let selected_position = filtered
        .iter()
        .position(|index| *index == open.selected)
        .unwrap_or(0);
    let start = selected_position
        .saturating_sub(visible_count.saturating_sub(1))
        .min(filtered.len().saturating_sub(visible_count));
    let mut rows = Vec::new();
    for (visible, entry_index) in filtered
        .iter()
        .copied()
        .skip(start)
        .take(visible_count)
        .enumerate()
    {
        let entry = &open.entries[entry_index];
        let rect = Rect::new(body.x, body.y + visible as u16 * 2, body.width, 2);
        rows.push((rect, entry_index));
        let selected = entry_index == open.selected;
        let style = if selected {
            Style::default().fg(contrast(p)).bg(p.accent)
        } else {
            base.fg(p.text)
        };
        buf.set_style(rect, style);
        put_text(
            buf,
            rect.x,
            rect.y,
            rect.width,
            &format!(" {}", entry.label),
            style.add_modifier(Modifier::BOLD),
        );
        let status = entry.status_label();
        if !status.is_empty() {
            put_right_text(buf, rect, rect.y, status, style);
        }
        put_text(
            buf,
            rect.x,
            rect.y + 1,
            rect.width,
            &format!(" {}", entry.path),
            if selected { style } else { base.fg(p.overlay0) },
        );
    }
    if filtered.is_empty() && body.height > 0 {
        put_text(
            buf,
            body.x,
            body.y,
            body.width,
            " no matching worktrees",
            base.fg(p.overlay0),
        );
    }
    // The status line sits two rows above the buttons, below the body.
    if i.height >= 6 {
        let status_row = i.height - 3;
        if open.opening {
            put_inner(buf, i, status_row, " opening…", base.fg(p.accent));
        } else if let Some(error) = open.error.as_deref() {
            put_inner(buf, i, status_row, &format!(" {error}"), base.fg(p.red));
        }
    }
    let buttons = row(i, &[10, 12], 2, i.height.saturating_sub(1));
    let [primary, cancel] = buttons.as_slice() else {
        return None;
    };
    button(
        buf,
        *primary,
        " ↵ open ",
        Style::default()
            .fg(contrast(p))
            .bg(p.accent)
            .add_modifier(Modifier::BOLD),
    );
    button(
        buf,
        *cancel,
        " esc cancel ",
        Style::default()
            .fg(p.text)
            .bg(p.surface0)
            .add_modifier(Modifier::BOLD),
    );
    Some(WorktreeRender {
        area: geom.outer,
        primary: *primary,
        cancel: *cancel,
        search,
        rows,
        cursor: cursor.filter(|_| !open.opening),
        ..Default::default()
    })
}

/// The create overlay's live path preview (the reference's
/// `sync_worktree_create_path`).
pub(crate) fn sync_create_path(create: &mut WorktreeCreate) {
    create.checkout_path = crate::worktree::checkout_path(
        &create.directory,
        &create.repo_name,
        create.branch.as_str(),
    );
    create.error = None;
}

/// The branch editor after a submit: trimmed and accepted, like the
/// reference's `trim_and_accept`.
pub(crate) fn accept_branch(branch: &mut TextEditor) {
    let trimmed = branch.trim().to_owned();
    branch.clear();
    branch.insert(&trimmed);
}
