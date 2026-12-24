//! An image behind a popup is cropped at cell boundaries around the popup
//! frame and its drop shadow instead of hiding whole or painting through;
//! closing the popup restores it without a new upload.

use super::graphics::{PIXELS_B64, apc, frame, term as graphics_term};
use super::shift_bypass::routing_app_with;
use super::*;
use crate::app::{pane, popup};
use crate::chrome::ClientShellConfig;

/// A VT whose program drew a 70x20 cell image in the top-left corner: it
/// fills most of the pane, so a centered half-size popup and its drop
/// shadow both overlap image cells.
fn big_vt() -> hc_vt::Vt {
    let mut vt = hc_vt::Vt::new(80, 24, 1 << 16);
    vt.enable_kitty_graphics().unwrap();
    vt.set_cell_px(10, 20);
    vt.feed(&apc("a=T,f=32,s=2,v=2,i=7,c=70,r=20,q=2", PIXELS_B64));
    vt
}

fn big_app(configure: impl FnOnce(&mut ClientShellConfig)) -> App {
    let (mut app, _) = routing_app_with(&["t1"], &big_vt, |shell| {
        shell.kitty_graphics = true;
        configure(shell);
    });
    app.host_kitty_graphics = Some(true);
    app
}

/// Opens a default-size (half the surface, centered) ephemeral popup.
fn open_popup(app: &mut App) {
    let mut pane = pane::Pane::new(app.pane_tx.clone(), app.open_attach.clone());
    pane.want(Some(pane::Spec {
        terminal: "t8".into(),
        role: pane::Role::Active,
    }));
    app.popup = Some(popup::PopupState {
        pane,
        terminal: "t8".into(),
        width: None,
        height: None,
        owner_tab: app.projection.snapshot.focused_tab_id.clone(),
        persistent: false,
        key: None,
        created_ms: 8,
        seen: false,
        worker: None,
    });
}

/// Reads one integer parameter out of a kitty command chunk.
fn param(chunk: &str, key: &str) -> Option<u32> {
    let start = chunk.find(key)? + key.len();
    let digits: String = chunk[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// Cells the frame's placements cover, summed over every `a=p` command.
fn placed_cells(out: &str) -> u32 {
    out.split("\x1b_G")
        .filter(|chunk| chunk.starts_with("a=p,"))
        .map(|chunk| param(chunk, "c=").unwrap_or(1) * param(chunk, "r=").unwrap_or(1))
        .sum()
}

#[tokio::test]
async fn a_popup_crops_the_image_behind_it_at_cell_boundaries() {
    let mut app = big_app(|_| {});
    let mut term = graphics_term();
    let first = frame(&mut app, &mut term);
    assert!(first.contains("a=p,i=10000,p=1,"), "{first:?}");
    // The pane's bottom rows sit under the mode bar, so even the
    // baseline frame crops the image — the count is what matters.
    let baseline_pieces = first.matches("a=p,").count();
    let whole = placed_cells(&first);
    assert!(whole > 0, "an image is placed: {first:?}");

    open_popup(&mut app);
    let out = frame(&mut app, &mut term);
    assert!(!out.contains("a=t,"), "cropping reuses the upload: {out:?}");
    assert!(
        out.matches("a=p,").count() > baseline_pieces,
        "the image splits into more pieces around the popup: {out:?}"
    );
    // Cropping re-places every visible piece, so the frame's placed cells
    // are the whole visible area — strictly less than the full image.
    assert!(
        placed_cells(&out) < whole,
        "the popup covers cells: {out:?}"
    );

    // Closing the popup restores the whole placement and retires the
    // extra pieces, still without uploading again.
    app.popup = None;
    let out = frame(&mut app, &mut term);
    assert!(!out.contains("a=t,"), "no re-upload on restore: {out:?}");
    assert!(
        out.contains("a=p,i=10000,p=1,"),
        "whole placement back: {out:?}"
    );
    assert!(
        out.matches("a=d,d=i,i=10000,").count() >= 2,
        "extra piece placements deleted: {out:?}"
    );
}

#[tokio::test]
async fn the_drop_shadow_crops_more_cells_than_the_bare_popup_frame() {
    // Shadow on: the default configuration.
    let mut app = big_app(|_| {});
    let mut term = graphics_term();
    frame(&mut app, &mut term);
    open_popup(&mut app);
    let shadowed = frame(&mut app, &mut term);
    assert!(app.shell.popup_shadow, "fixture expects the default shadow");

    // Shadow off: same geometry, less occlusion.
    let mut plain_app = big_app(|shell| shell.popup_shadow = false);
    let mut plain_term = graphics_term();
    frame(&mut plain_app, &mut plain_term);
    open_popup(&mut plain_app);
    let plain = frame(&mut plain_app, &mut plain_term);

    // Both frames re-place every visible piece, so their placed-cell
    // totals compare directly: the shadowed frame covers strictly more.
    assert!(
        placed_cells(&shadowed) < placed_cells(&plain),
        "the shadow must occlude cells too: shadowed {}, plain {}",
        placed_cells(&shadowed),
        placed_cells(&plain)
    );
}

#[tokio::test]
async fn scrolling_under_an_open_popup_keeps_the_crop_without_uploading() {
    let mut app = big_app(|_| {});
    let mut term = graphics_term();
    frame(&mut app, &mut term);
    open_popup(&mut app);
    frame(&mut app, &mut term);

    // The program scrolls one line while the popup floats above: pieces
    // move, nothing uploads.
    app.displayed_pane_mut("t1")
        .unwrap()
        .vt()
        .unwrap()
        .feed(b"\x1b[24;1H\n");
    let out = frame(&mut app, &mut term);
    assert!(!out.contains("a=t,"), "no re-upload on scroll: {out:?}");

    // Scrolling the image fully out deletes every piece placement while
    // the pixels stay cached off-screen.
    app.displayed_pane_mut("t1")
        .unwrap()
        .vt()
        .unwrap()
        .feed(b"\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n");
    let out = frame(&mut app, &mut term);
    assert!(!out.contains("a=p,"), "nothing visible: {out:?}");
    assert!(out.contains("a=d,d=i,i=10000,p=1,"), "{out:?}");
    assert!(!out.contains("d=I"), "pixels stay cached: {out:?}");
}

#[tokio::test]
async fn an_unchanged_frame_under_the_same_popup_emits_nothing() {
    let mut app = big_app(|_| {});
    let mut term = graphics_term();
    frame(&mut app, &mut term);

    open_popup(&mut app);
    frame(&mut app, &mut term);
    // The crop settles: identical geometry and identical pieces mean
    // the next frame has nothing to say.
    assert_eq!(frame(&mut app, &mut term), "");
}
