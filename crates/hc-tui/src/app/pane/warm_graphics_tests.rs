//! A warm attach replays the screen into the VT the pane already has. The
//! replay carries no pixels, so images the program still shows must survive
//! it; an erase the program itself sends later still clears them.

use super::*;

/// The screen-only replay the core sends for a warm attach.
const WARM_PREFIX: &[u8] = b"\x18\x1b[!p\x1b[H\x1b[2J";
/// A 2x2 RGBA image shown over 4x2 cells at the cursor.
pub(super) const IMAGE: &[u8] =
    b"\x1b_Ga=T,f=32,s=2,v=2,i=7,c=4,r=2,q=2;/wAA/wD/AP8AAP///////w==\x1b\\";

/// The same image uploaded but not shown.
const UPLOADED_ONLY: &[u8] = b"\x1b_Ga=t,f=32,s=2,v=2,i=7,q=2;/wAA/wD/AP8AAP///////w==\x1b\\";

/// Paints `screen` on an active pane with images on, hands its VT to an
/// observer, and returns the observer once its warm attach is live.
pub(super) async fn warm_observer(
    screen: &[u8],
) -> (
    Pane,
    mpsc::Receiver<PaneEv>,
    FakeCore,
    mpsc::Receiver<(FakeCore, AttachParams)>,
) {
    let (mut active, mut rx, mut accept) = rig();
    active.set_kitty_graphics(true);
    active.want(Some(spec(Role::Active)));
    let mut core = serve(&mut accept, true).await;
    step(&mut active, &mut rx).await;
    paint(&mut active, &mut rx, &mut core, b"first screen").await;
    raw_paint(&mut active, &mut rx, &mut core, screen).await;
    assert!(active.vt().unwrap().kitty_image(7).is_some());

    let retained = active.take_retained().expect("a screen to hand over");
    let (mut observer, mut orx, mut oaccept) = rig();
    observer.want_retained(Some(spec(Role::Observe)), Some(retained));
    let (mut ocore, params) = timeout(T, oaccept.recv()).await.unwrap().unwrap();
    assert_eq!(params.history, 0);
    ocore
        .serve_attach(testcore::attach_result(
            CH,
            testcore::minimal_terminal(),
            true,
        ))
        .await;
    step_until_live(&mut observer, &mut orx).await;
    (observer, orx, ocore, oaccept)
}

fn warm_replay(text: &str) -> Vec<u8> {
    let mut replay = WARM_PREFIX.to_vec();
    replay.extend_from_slice(text.as_bytes());
    replay
}

pub(super) fn placements(pane: &mut Pane) -> usize {
    pane.vt().unwrap().kitty_placements().unwrap().len()
}

#[tokio::test]
async fn a_warm_repaint_keeps_the_images_the_program_shows() {
    let (mut observer, mut rx, mut core, _accept) = warm_observer(IMAGE).await;
    let mut replay = WARM_PREFIX.to_vec();
    replay.extend_from_slice(b"warm screen");
    paint(&mut observer, &mut rx, &mut core, &replay).await;

    assert!(vt_text(&mut observer).contains("warm screen"));
    assert_eq!(placements(&mut observer), 1);
    let image = observer.vt().unwrap().kitty_image(7).expect("pixels kept");
    assert_eq!((image.info.width, image.info.height), (2, 2));
}

#[tokio::test]
async fn a_warm_repaint_of_the_alternate_screen_keeps_its_images() {
    let mut screen = b"\x1b[?1049h\x1b[H\x1b[2J".to_vec();
    screen.extend_from_slice(IMAGE);
    let (mut observer, mut rx, mut core, _accept) = warm_observer(&screen).await;
    let mut replay = WARM_PREFIX.to_vec();
    replay.extend_from_slice(b"\x1b[?1049h\x1b[H\x1b[2Jfull-screen app");
    paint(&mut observer, &mut rx, &mut core, &replay).await;

    assert!(observer.vt().unwrap().alt_screen().unwrap());
    assert!(vt_text(&mut observer).contains("full-screen app"));
    assert_eq!(placements(&mut observer), 1);
}

#[tokio::test]
async fn exiting_a_full_screen_app_after_a_warm_replay_restores_the_shell() {
    let mut screen = b"\x1b[?1049h".to_vec();
    screen.extend_from_slice(IMAGE);
    let (mut observer, mut rx, mut core, _accept) = warm_observer(&screen).await;

    // Unlike an in-place repaint, the core can explicitly reset the screen
    // modes before repainting the alternate screen.
    paint(
        &mut observer,
        &mut rx,
        &mut core,
        b"\x18\x1b[!p\x1b[?1049l\x1b[?1047l\x1b[?47l\x1b[H\x1b[2Jshell\x1b[?1049h\x1b[H\x1b[2Jeditor",
    )
    .await;
    assert!(observer.vt().unwrap().alt_screen().unwrap());
    assert!(vt_text(&mut observer).contains("editor"));

    raw_paint(&mut observer, &mut rx, &mut core, b"\x1b[?1049l\r\nprompt").await;
    assert!(!observer.vt().unwrap().alt_screen().unwrap());
    let text = vt_text(&mut observer);
    assert!(text.contains("shell") && text.contains("prompt"));
    assert!(!text.contains("editor"));
}

#[tokio::test]
async fn an_erase_the_program_sends_after_the_replay_still_clears_images() {
    let (mut observer, mut rx, mut core, _accept) = warm_observer(IMAGE).await;
    let mut replay = WARM_PREFIX.to_vec();
    replay.extend_from_slice(b"warm screen");
    paint(&mut observer, &mut rx, &mut core, &replay).await;
    raw_paint(&mut observer, &mut rx, &mut core, b"\x1b[H\x1b[2J").await;

    assert_eq!(placements(&mut observer), 0);
}

#[tokio::test]
async fn a_warm_repaint_keeps_an_image_that_was_uploaded_but_not_shown() {
    let (mut observer, mut rx, mut core, _accept) = warm_observer(UPLOADED_ONLY).await;
    assert_eq!(placements(&mut observer), 0);
    let mut replay = WARM_PREFIX.to_vec();
    replay.extend_from_slice(b"warm screen");
    paint(&mut observer, &mut rx, &mut core, &replay).await;

    assert!(observer.vt().unwrap().kitty_image(7).is_some());
}

#[tokio::test]
async fn a_warm_repaint_on_the_alternate_screen_keeps_mode_1049_set() {
    let mut screen = b"\x1b[?1049h\x1b[H\x1b[2J".to_vec();
    screen.extend_from_slice(IMAGE);
    let (mut observer, mut rx, mut core, _accept) = warm_observer(&screen).await;
    let mut replay = WARM_PREFIX.to_vec();
    replay.extend_from_slice(b"\x1b[?1049h\x1b[H\x1b[2Jfull-screen app");
    paint(&mut observer, &mut rx, &mut core, &replay).await;

    let vt = observer.vt().unwrap();
    vt.take_replies().unwrap();
    vt.feed(b"\x1b[?1049$p");
    let reply = String::from_utf8(vt.take_replies().unwrap()).unwrap();
    assert_eq!(reply, "\x1b[?1049;1$y");
}

#[tokio::test]
async fn an_observer_resize_repaint_keeps_the_images_the_program_shows() {
    let (mut observer, mut rx, mut core, _accept) = warm_observer(IMAGE).await;
    paint(
        &mut observer,
        &mut rx,
        &mut core,
        &warm_replay("first replay"),
    )
    .await;
    core.send_stream(CH, Kind::Resize, &[80, 0, 24, 0]).await;
    step(&mut observer, &mut rx).await;
    assert!(matches!(&observer.state, State::Live(live) if live.repaint.is_some()));
    let mut replay = WARM_PREFIX.to_vec();
    replay.extend_from_slice(b"resized screen");
    paint(&mut observer, &mut rx, &mut core, &replay).await;

    assert!(vt_text(&mut observer).contains("resized screen"));
    assert_eq!(placements(&mut observer), 1);
}

#[tokio::test]
async fn a_resize_repaint_split_inside_the_erase_still_keeps_the_images() {
    let (mut observer, mut rx, mut core, _accept) = warm_observer(IMAGE).await;
    paint(
        &mut observer,
        &mut rx,
        &mut core,
        &warm_replay("first replay"),
    )
    .await;
    core.send_stream(CH, Kind::Resize, &[80, 0, 24, 0]).await;
    step(&mut observer, &mut rx).await;
    // The first chunk ends in the middle of `ESC [ H ESC [ 2 J`.
    raw_paint(&mut observer, &mut rx, &mut core, b"\x18\x1b[!p\x1b[H\x1b[").await;
    raw_paint(&mut observer, &mut rx, &mut core, b"2Jrepainted\x1b[?9001l").await;

    assert!(vt_text(&mut observer).contains("repainted"));
    assert_eq!(placements(&mut observer), 1);
}
