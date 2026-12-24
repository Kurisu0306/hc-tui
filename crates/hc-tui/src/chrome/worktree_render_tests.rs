//! Worktree overlay rendering on tiny and narrow terminals (issue #129):
//! no overlay may index past the buffer, and a wide-glyph path must wrap
//! without splitting a character.
use super::palette::Palette;
use super::text_editor::TextEditor;
use super::worktree::{
    WorktreeCreate, WorktreeOpen, WorktreeOpenEntry, WorktreeOverlay, WorktreeRemove,
};
use super::worktree_render::render_worktree_overlay_with_shadow;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

fn create() -> WorktreeOverlay {
    WorktreeOverlay::Create(WorktreeCreate {
        machine: None,
        repo_name: "acme".into(),
        repo_root: "/home/user/acme".into(),
        directory: "/home/user/.herdr/worktrees".into(),
        branch: TextEditor::new("worktree/clear-river", true),
        checkout_path: "/home/user/.herdr/worktrees/acme/clear-river".into(),
        error: Some("branch is required".into()),
        creating: false,
    })
}

fn open() -> WorktreeOverlay {
    let entry = |label: &str| WorktreeOpenEntry {
        path: format!("/home/user/{label}"),
        branch: Some(label.into()),
        is_linked_worktree: true,
        is_detached: false,
        open_workspace_id: None,
        label: label.into(),
    };
    WorktreeOverlay::Open(WorktreeOpen {
        machine: None,
        entries: vec![entry("main"), entry("feat-x"), entry("feat-y")],
        selected: 0,
        query: TextEditor::default(),
        search_focused: true,
        error: Some("could not open".into()),
        opening: false,
    })
}

fn remove() -> WorktreeOverlay {
    WorktreeOverlay::Remove(WorktreeRemove {
        workspace_id: "w1".into(),
        machine: None,
        repo_root: "/home/user/acme".into(),
        path: "/home/user/.herdr/worktrees/acme/feat-x".into(),
        dirty: true,
        unpushed: vec!["sub".into()],
        submodules: 0,
        locked: None,
        force_confirmation: true,
        error: Some("It changed since this opened.".into()),
        removing: false,
    })
}

#[test]
fn every_overlay_draws_on_every_small_terminal_size() {
    let palette = Palette::catppuccin();
    for overlay in [create(), open(), remove()] {
        for width in 1..=100 {
            for height in 1..=30 {
                let mut buf = Buffer::empty(Rect::new(0, 0, width, height));
                // A panic here fails the test: an index past the buffer.
                let _ = render_worktree_overlay_with_shadow(&mut buf, &overlay, &palette, true);
            }
        }
    }
}

#[test]
fn a_wide_glyph_warning_wraps_on_char_boundaries() {
    let palette = Palette::catppuccin();
    let mut overlay = remove();
    if let WorktreeOverlay::Remove(remove) = &mut overlay {
        // One unbroken 100-column word of double-width glyphs.
        remove.unpushed = vec!["模块".repeat(25)];
    }
    let mut buf = Buffer::empty(Rect::new(0, 0, 120, 40));
    let render = render_worktree_overlay_with_shadow(&mut buf, &overlay, &palette, true);
    assert!(render.is_some());
}

fn screen(buf: &Buffer) -> String {
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_short_terminal_clips_rows_and_never_offers_a_delete_it_cannot_show() {
    let palette = Palette::catppuccin();
    for overlay in [create(), open(), remove()] {
        for height in 4..=12 {
            let mut buf = Buffer::empty(Rect::new(0, 0, 100, height));
            let render = render_worktree_overlay_with_shadow(&mut buf, &overlay, &palette, false);
            let render = render.expect("renders");
            let screen = screen(&buf);
            let rows: Vec<&str> = screen.lines().collect();
            let top = rows
                .iter()
                .position(|r| r.contains('╭'))
                .expect("frame top");
            let bottom = rows
                .iter()
                .rposition(|r| r.contains('╰'))
                .expect("frame bottom");
            // The delete button shows only with the whole confirmation
            // (path, warnings, buttons) on screen.
            if let WorktreeOverlay::Remove(_) = overlay {
                assert_eq!(
                    render.confirm_visible,
                    screen.contains("delete anyway"),
                    "height {height}:\n{screen}"
                );
            }
            if render.confirm_visible || !matches!(overlay, WorktreeOverlay::Remove(_)) {
                assert!(screen.contains("esc cancel"), "{screen}");
            }
            // The host behind the popup was blank: text outside the
            // frame's rows leaked from an unclipped inner row.
            // Neither border row carries text from an unclipped inner row.
            for y in [top, bottom] {
                assert!(
                    !rows[y].chars().any(char::is_alphanumeric),
                    "height {height}, border row {y}:\n{screen}"
                );
            }
            for (y, row) in rows.iter().enumerate() {
                if y < top || y > bottom {
                    assert!(row.trim().is_empty(), "height {height}, row {y}:\n{screen}");
                }
            }
        }
    }
}

fn rows_of(buf: &Buffer) -> Vec<String> {
    screen(buf).lines().map(str::to_owned).collect()
}

/// The checkout path and warnings wrap to the popup's real width, so on
/// a narrow terminal every piece of them is still on screen.
#[test]
fn the_path_and_warnings_wrap_to_a_narrow_terminal() {
    let palette = Palette::catppuccin();
    let mut overlay = remove();
    if let WorktreeOverlay::Remove(remove) = &mut overlay {
        remove.path = "/home/user/.herdr/worktrees/acme-shop/feature-branch-x".into();
        remove.unpushed = vec!["vendor-lib".into()];
    }
    let mut buf = Buffer::empty(Rect::new(0, 0, 40, 30));
    let render =
        render_worktree_overlay_with_shadow(&mut buf, &overlay, &palette, false).expect("renders");
    assert!(render.confirm_visible, "{}", screen(&buf));
    let flat: String = rows_of(&buf)
        .iter()
        .map(|row| row.trim_matches(|c: char| c.is_whitespace() || "│╭╮╰╯─".contains(c)))
        .collect();
    assert!(
        flat.contains("/home/user/.herdr/worktrees/acme-shop/feature-branch-x"),
        "the whole path shows:\n{}",
        screen(&buf)
    );
    assert!(flat.contains("vendor-lib"), "{}", screen(&buf));
    assert!(flat.contains("be lost."), "{}", screen(&buf));
    assert!(flat.contains("workspace will close."), "{}", screen(&buf));
}

#[test]
fn a_submodule_checkout_names_the_forced_removal() {
    let palette = Palette::catppuccin();
    let mut overlay = remove();
    if let WorktreeOverlay::Remove(remove) = &mut overlay {
        remove.dirty = false;
        remove.unpushed = Vec::new();
        remove.submodules = 2;
    }
    let mut buf = Buffer::empty(Rect::new(0, 0, 100, 30));
    render_worktree_overlay_with_shadow(&mut buf, &overlay, &palette, false);
    assert!(screen(&buf).contains("2 submodules"), "{}", screen(&buf));
}
