//! Pane programs learn whether images work from the pane's VT: the answer
//! travels to the core as an automatic reply, never as typed input.

use super::*;

/// What a program sends to ask whether the terminal supports images.
const QUERY: &[u8] = b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\";

async fn answer_to(enabled: bool) -> Vec<u8> {
    let (mut pane, mut rx, mut accept) = rig();
    pane.set_kitty_graphics(enabled);
    pane.want(Some(spec(Role::Active)));
    let mut core = serve(&mut accept, true).await;
    step(&mut pane, &mut rx).await;
    paint(&mut pane, &mut rx, &mut core, QUERY).await;
    // Primary DA ends the answer: replies arrive in query order.
    paint(&mut pane, &mut rx, &mut core, b"\x1b[c").await;
    read_kind(&mut core, CH, Kind::AutomaticInput).await.payload
}

#[tokio::test]
async fn enabled_pane_tells_programs_images_work() {
    let answer = answer_to(true).await;
    assert!(answer.starts_with(b"\x1b_Gi=31;OK\x1b\\"), "{answer:?}");
}

#[tokio::test]
async fn pane_without_the_setting_does_not_claim_image_support() {
    let answer = answer_to(false).await;
    assert!(!answer.windows(2).any(|w| w == b"OK"), "{answer:?}");
}

#[tokio::test]
async fn without_automatic_input_the_image_answer_never_reaches_the_program() {
    // The attach did not negotiate `automatic_input`, so the pane's answers
    // go out as ordinary input. A graphics answer there would type itself
    // into the program, so it stays home; the DA answer still goes out.
    let (mut pane, mut rx, mut accept) = rig();
    pane.set_kitty_graphics(true);
    pane.want(Some(spec(Role::Active)));
    let (mut core, _params) = timeout(T, accept.recv()).await.unwrap().unwrap();
    let mut result = testcore::attach_result(CH, testcore::minimal_terminal(), true);
    result["automatic_input"] = serde_json::json!(false);
    core.serve_attach(result).await;
    step(&mut pane, &mut rx).await;
    paint(&mut pane, &mut rx, &mut core, QUERY).await;
    paint(&mut pane, &mut rx, &mut core, b"\x1b[c").await;
    let answer = read_kind(&mut core, CH, Kind::Data).await.payload;
    assert!(answer.starts_with(b"\x1b[?"), "{answer:?}");
    assert!(!answer.windows(3).any(|w| w == b"\x1b_G"), "{answer:?}");
}

#[tokio::test]
async fn switching_the_setting_changes_what_an_open_pane_answers() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.set_kitty_graphics(true);
    pane.want(Some(spec(Role::Active)));
    let mut core = serve(&mut accept, true).await;
    step(&mut pane, &mut rx).await;
    paint(&mut pane, &mut rx, &mut core, b"ready").await;

    pane.set_kitty_graphics(false);
    paint(&mut pane, &mut rx, &mut core, QUERY).await;
    paint(&mut pane, &mut rx, &mut core, b"\x1b[c").await;
    let answer = read_kind(&mut core, CH, Kind::AutomaticInput).await.payload;
    assert!(!answer.windows(2).any(|w| w == b"OK"), "{answer:?}");

    pane.set_kitty_graphics(true);
    paint(&mut pane, &mut rx, &mut core, QUERY).await;
    paint(&mut pane, &mut rx, &mut core, b"\x1b[c").await;
    let answer = read_kind(&mut core, CH, Kind::AutomaticInput).await.payload;
    assert!(answer.starts_with(b"\x1b_Gi=31;OK\x1b\\"), "{answer:?}");
}
