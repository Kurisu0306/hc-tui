// Derived from herdr src/client/shell/worktree_overlays.rs (Apache-2.0).
//! The remove confirmation's rendering (issue #129), split from
//! `worktree_render` for the file-size guideline: red-accented popup
//! with the checkout path, the keep-the-branch line, the wrapped
//! dirty/unpushed warnings and the escalating force button.

use super::dialogs::{button, contrast, row};
use super::palette::Palette;
use super::popup_frame::{PopupChrome, open_centered, overlay_bg};
use super::popup_geometry::resolve_centered;
use super::render::display_width;
use super::worktree::WorktreeRemove;
use super::worktree_render::{WorktreeRender, put_inner};
use ratatui::buffer::Buffer;
use ratatui::style::{Modifier, Style};

/// The delete and cancel buttons plus the gap between them.
const BUTTONS_WIDTH: u16 = 18 + 2 + 12;

pub(super) fn render_remove(
    buf: &mut Buffer,
    remove: &WorktreeRemove,
    p: &Palette,
    shadow: bool,
) -> Option<WorktreeRender> {
    // Everything the user consents to losing is wrapped to the popup's
    // real inner width (one column goes to the leading space) so none of
    // it is cut off at the edge.
    let probe = resolve_centered(buf.area, 70, 8, 4, 4, PopupChrome::Standard)?;
    let wrap_width = usize::from(probe.inner.width.saturating_sub(1)).max(1);
    let wrap = |text: &str| wrap_lines(text, wrap_width);
    let path_lines = wrap(&remove.path);
    let branch_lines = wrap("The branch is not deleted. The workspace will close.");
    let warnings: Vec<String> = remove.warnings().iter().flat_map(|w| wrap(w)).collect();
    let status = if remove.removing {
        Some(("removing…".to_owned(), p.accent))
    } else {
        remove
            .error
            .clone()
            .or_else(|| remove.locked_message())
            .map(|text| (text, p.red))
    };
    let status_lines = status
        .as_ref()
        .map(|(text, _)| wrap(text))
        .unwrap_or_default();
    // Row plan: title, intro, path, branch note, warnings, a gap, the
    // status (one row reserved), a gap, the buttons.
    let intro_at = 1;
    let path_at = 2;
    let branch_at = path_at + path_lines.len() as u16;
    let warnings_at = branch_at + branch_lines.len() as u16;
    let status_at = warnings_at + warnings.len() as u16 + 1;
    let buttons_at = status_at + status_lines.len().max(1) as u16 + 1;
    let content_h = buttons_at + 1;
    let geom = open_centered(
        buf,
        buf.area,
        70,
        content_h,
        4,
        4,
        p.red,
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
        " delete worktree checkout?",
        base.fg(p.red).add_modifier(Modifier::BOLD),
    );
    // A terminal too small for the whole confirmation shows no delete
    // button: the user must not confirm what is not on screen.
    // The buttons row needs 18 + 2 + 12 columns: `esc cancel` must show
    // whole beside the delete button.
    if i.height < content_h || i.width <= wrap_width as u16 || i.width < BUTTONS_WIDTH {
        put_inner(
            buf,
            i,
            intro_at,
            " Enlarge the terminal to see what this deletes.",
            base.fg(p.text),
        );
        let mut cancel = Default::default();
        if i.height > 3
            && let Some(rect) = row(i, &[12], 2, 3).first().copied()
        {
            button(
                buf,
                rect,
                " esc cancel ",
                Style::default()
                    .fg(p.text)
                    .bg(p.surface0)
                    .add_modifier(Modifier::BOLD),
            );
            cancel = rect;
        }
        return Some(WorktreeRender {
            area: geom.outer,
            cancel,
            ..Default::default()
        });
    }
    put_inner(
        buf,
        i,
        intro_at,
        " This removes the checkout folder:",
        base.fg(p.text),
    );
    let mut put_lines = |lines: &[String], at: u16, color| {
        for (offset, line) in lines.iter().enumerate() {
            put_inner(
                buf,
                i,
                at + offset as u16,
                &format!(" {line}"),
                base.fg(color),
            );
        }
    };
    put_lines(&path_lines, path_at, p.subtext0);
    put_lines(&branch_lines, branch_at, p.text);
    put_lines(&warnings, warnings_at, p.red);
    if let Some((_, color)) = status {
        put_lines(&status_lines, status_at, color);
    }
    let buttons = row(i, &[18, 12], 2, buttons_at);
    let [primary, cancel] = buttons.as_slice() else {
        return None;
    };
    button(
        buf,
        *primary,
        if remove.force_confirmation {
            " ↵ delete anyway "
        } else {
            " ↵ remove "
        },
        Style::default()
            .fg(contrast(p))
            .bg(p.red)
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
        cursor: None,
        confirm_visible: true,
        ..Default::default()
    })
}

/// Word-wrap to `width` columns; a word longer than the width splits
/// hard. Used for the remove warnings, which name submodules.
fn wrap_lines(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let mut word = word;
        loop {
            let candidate = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if display_width(&candidate) <= width as u16 {
                line = candidate;
                break;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                continue;
            }
            // One overlong word: split it at the width.
            // Cut on char boundaries; always take at least one char so a
            // wide glyph never loops forever.
            let end = word
                .char_indices()
                .map(|(start, c)| start + c.len_utf8())
                .take_while(|&end| display_width(&word[..end]) <= width as u16)
                .last()
                .or_else(|| word.chars().next().map(char::len_utf8))
                .unwrap_or(0);
            lines.push(word[..end].to_owned());
            word = &word[end..];
            if word.is_empty() {
                break;
            }
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}
