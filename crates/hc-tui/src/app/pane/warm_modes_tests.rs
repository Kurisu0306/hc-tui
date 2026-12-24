//! The core's warm replay of a full-screen app resets the screen modes: it
//! leaves the alternate screen, repaints the primary one, then enters the
//! alternate screen again. The VT must end on the right screen with exact
//! mode flags and clean cells, and the app's images must survive.

use super::warm_graphics_tests::{IMAGE, placements, warm_observer};
use super::*;

/// The replay up to the primary screen's paint.
const RESET_PREFIX: &[u8] =
    b"\x18\x1b[!p\x1b[?1049l\x1b[?1047l\x1b[?47l\x1b[H\x1b[2Jshell\x1b[1;1H\x1b[0m";
/// The rest: enter the alternate screen and paint it without erasing it.
const ALT_PAINT: &[u8] = b"\x1b[?1049h\x1b[!p\x1b[Heditor";

fn replay(primary_end: &[u8]) -> Vec<u8> {
    [RESET_PREFIX, primary_end, ALT_PAINT].concat()
}

/// `(47, 1047, 1049)` as the VT reports them.
fn screen_modes(pane: &mut Pane) -> (bool, bool, bool) {
    let vt = pane.vt().unwrap();
    (
        vt.mode(47).unwrap(),
        vt.mode(1047).unwrap(),
        vt.mode(1049).unwrap(),
    )
}

fn row_text(pane: &mut Pane, y: usize) -> String {
    let frame = pane.vt().unwrap().frame(0).unwrap();
    let row = frame.rows.iter().filter(|r| r.y >= 0).nth(y).unwrap();
    row.cells.iter().map(|c| c.text.as_str()).collect()
}

/// An app's alternate screen: stale text on row 3, the image at the top.
fn alt_screen_with_image(enter: &[u8]) -> Vec<u8> {
    [enter, b"\x1b[H\x1b[2J\x1b[3;1Hstale text\x1b[H", IMAGE].concat()
}

#[tokio::test]
async fn a_mode_reset_replay_keeps_images_and_leaves_exact_mode_flags() {
    let screen = alt_screen_with_image(b"\x1b[?1049h");
    let (mut observer, mut rx, mut core, _accept) = warm_observer(&screen).await;
    paint(&mut observer, &mut rx, &mut core, &replay(b"")).await;

    assert!(observer.vt().unwrap().alt_screen().unwrap());
    let text = vt_text(&mut observer);
    assert!(
        text.contains("editor") && !text.contains("stale"),
        "{text:?}"
    );
    assert_eq!(placements(&mut observer), 1);
    assert_eq!(screen_modes(&mut observer), (false, false, true));

    // The app exits: the shell screen comes back without the editor.
    raw_paint(&mut observer, &mut rx, &mut core, b"\x1b[?1049l\r\nprompt").await;
    assert!(!observer.vt().unwrap().alt_screen().unwrap());
    let text = vt_text(&mut observer);
    assert!(
        text.contains("shell") && text.contains("prompt"),
        "{text:?}"
    );
    assert!(!text.contains("editor"), "{text:?}");
    assert_eq!(screen_modes(&mut observer), (false, false, false));
}

#[tokio::test]
async fn the_primary_screens_background_does_not_fill_the_alternate_screen() {
    let screen = alt_screen_with_image(b"\x1b[?1049h");
    let (mut observer, mut rx, mut core, _accept) = warm_observer(&screen).await;
    paint(&mut observer, &mut rx, &mut core, &replay(b"\x1b[44m")).await;

    assert!(observer.vt().unwrap().alt_screen().unwrap());
    let frame = observer.vt().unwrap().frame(0).unwrap();
    let blank = &frame.rows.iter().find(|r| r.y == 5).unwrap().cells[10];
    assert_eq!(blank.text, "");
    assert_eq!(blank.bg, hc_vt::CellColor::Default);
    assert_eq!(placements(&mut observer), 1);
}

#[tokio::test]
async fn a_primary_origin_mode_and_margins_still_erase_the_whole_alternate_screen() {
    let screen = alt_screen_with_image(b"\x1b[?1049h");
    let (mut observer, mut rx, mut core, _accept) = warm_observer(&screen).await;
    // Top margin at row 5 with origin mode: a bare `CSI H` homes to row 5.
    paint(
        &mut observer,
        &mut rx,
        &mut core,
        &replay(b"\x1b[5;20r\x1b[?6h"),
    )
    .await;

    assert!(observer.vt().unwrap().alt_screen().unwrap());
    let text = vt_text(&mut observer);
    assert!(!text.contains("stale"), "{text:?}");
    assert!(row_text(&mut observer, 0).starts_with("editor"));
    assert_eq!(placements(&mut observer), 1);
}

#[tokio::test]
async fn an_app_that_exited_while_detached_comes_back_on_the_primary_screen() {
    let screen = alt_screen_with_image(b"\x1b[?1049h");
    let (mut observer, mut rx, mut core, _accept) = warm_observer(&screen).await;
    // The core shows only the primary screen: the app is gone.
    paint(&mut observer, &mut rx, &mut core, RESET_PREFIX).await;

    assert!(!observer.vt().unwrap().alt_screen().unwrap());
    let text = vt_text(&mut observer);
    assert!(
        text.contains("shell") && !text.contains("stale"),
        "{text:?}"
    );
    assert_eq!(screen_modes(&mut observer), (false, false, false));

    // The next app enters a fresh alternate screen: the old image is gone.
    raw_paint(&mut observer, &mut rx, &mut core, b"\x1b[?1049hnext").await;
    assert!(observer.vt().unwrap().alt_screen().unwrap());
    assert_eq!(placements(&mut observer), 0);
    assert!(!vt_text(&mut observer).contains("stale"));
}

#[tokio::test]
async fn apps_that_entered_with_47_or_1047_keep_their_images() {
    for enter in [b"\x1b[?47h".as_slice(), b"\x1b[?1047h"] {
        let screen = alt_screen_with_image(enter);
        let (mut observer, mut rx, mut core, _accept) = warm_observer(&screen).await;
        paint(&mut observer, &mut rx, &mut core, &replay(b"")).await;

        assert!(observer.vt().unwrap().alt_screen().unwrap(), "{enter:?}");
        assert_eq!(placements(&mut observer), 1, "{enter:?}");
        assert_eq!(
            screen_modes(&mut observer),
            (false, false, true),
            "{enter:?}"
        );
    }
}

#[tokio::test]
async fn a_resize_that_interrupts_a_mode_reset_repaint_still_keeps_the_images() {
    let screen = alt_screen_with_image(b"\x1b[?1049h");
    let (mut observer, mut rx, mut core, _accept) = warm_observer(&screen).await;
    paint(&mut observer, &mut rx, &mut core, &replay(b"")).await;

    core.send_stream(CH, Kind::Resize, &[80, 0, 24, 0]).await;
    step(&mut observer, &mut rx).await;
    // The repaint stops on the primary screen, before its re-entry.
    raw_paint(&mut observer, &mut rx, &mut core, RESET_PREFIX).await;
    core.send_stream(CH, Kind::Resize, &[80, 0, 24, 0]).await;
    step(&mut observer, &mut rx).await;
    let mut second = replay(b"");
    second.extend_from_slice(b"\x1b[?9001l");
    raw_paint(&mut observer, &mut rx, &mut core, &second).await;

    assert!(observer.vt().unwrap().alt_screen().unwrap());
    assert!(vt_text(&mut observer).contains("editor"));
    assert_eq!(placements(&mut observer), 1);
    assert_eq!(screen_modes(&mut observer), (false, false, true));
}
