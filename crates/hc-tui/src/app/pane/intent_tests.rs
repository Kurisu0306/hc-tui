//! Explicit sizing intent (`OpenIntent`, `SizeIntent`) and `registered_grid`
//! synchronization before human input.
use super::*;
use crate::config::DEFAULT_ATTACH_HISTORY_LINES;

#[tokio::test]
async fn passive_cold_active_and_size_lease_never_claim_even_when_seeded_on_idle() {
    for (role, expected_history) in [
        (Role::Active, DEFAULT_ATTACH_HISTORY_LINES),
        (Role::SizeLease, 0),
    ] {
        let (mut pane, mut rx, mut accept) = rig();
        // Seeding Idle before a passive open must not set a disconnected resize flag.
        pane.allocated(100, 30);
        pane.want_with_intent(Some(spec(role)), OpenIntent::PASSIVE);
        let (mut core, params) = timeout(T, accept.recv()).await.unwrap().unwrap();
        assert!(!params.observe);
        assert!(
            params.resumed,
            "{role:?} passive open must send resumed=true"
        );
        assert_eq!(params.history, expected_history);
        assert_eq!((params.cols, params.rows), (100, 30));
        core.serve_attach(testcore::attach_result(
            CH,
            testcore::minimal_terminal(),
            true,
        ))
        .await;
        step_until_live(&mut pane, &mut rx).await;
        no_kind(
            &mut core,
            CH,
            &[Kind::Resize, Kind::Focus, Kind::Data, Kind::AutomaticInput],
            40,
        )
        .await;
    }
}

#[tokio::test]
async fn passive_allocation_while_opening_and_live_never_resizes_and_updates_notice() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.allocated(80, 24);
    pane.want_with_intent(Some(spec(Role::Active)), OpenIntent::PASSIVE);
    // Passive geometry change while opening creates no eager RESIZE on reply.
    pane.allocate(110, 32, SizeIntent::Passive);
    let (mut core, params) = timeout(T, accept.recv()).await.unwrap().unwrap();
    assert!(params.resumed);
    assert_eq!((params.cols, params.rows), (80, 24));
    core.serve_attach(testcore::attach_result(
        CH,
        testcore::minimal_terminal(),
        true,
    ))
    .await;
    step_until_live(&mut pane, &mut rx).await;
    paint(&mut pane, &mut rx, &mut core, b"ready").await;
    no_kind(&mut core, CH, &[Kind::Resize, Kind::Focus], 40).await;
    assert!(
        pane.notice().is_some_and(|n| n.take_control),
        "allocated (110x32) differs from core (80x24) even though registered_grid is 80x24"
    );

    // Passive change back to match core hides the notice without sending RESIZE.
    pane.allocate(80, 24, SizeIntent::Passive);
    assert!(pane.notice().is_none());
    no_kind(&mut core, CH, &[Kind::Resize, Kind::Focus], 30).await;

    // Passive live resize updates allocated & shows notice with zero RESIZE frames.
    pane.allocate(120, 40, SizeIntent::Passive);
    assert!(pane.notice().is_some_and(|n| n.take_control));
    no_kind(&mut core, CH, &[Kind::Resize, Kind::Focus], 40).await;
}

#[tokio::test]
async fn human_input_syncs_stale_registered_grid_before_data_and_skips_when_current() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.allocated(80, 24);
    pane.want_with_intent(Some(spec(Role::Active)), OpenIntent::PASSIVE);
    let mut core = serve(&mut accept, true).await;
    step_until_live(&mut pane, &mut rx).await;
    paint(&mut pane, &mut rx, &mut core, b"ready").await;

    // Passive allocation makes registered_grid (80x24) stale relative to allocated (120x40).
    pane.allocate(120, 40, SizeIntent::Passive);
    no_kind(&mut core, CH, &[Kind::Resize], 30).await;

    // Human input sends RESIZE(120x40) strictly before DATA("a").
    pane.key(&key('a'));
    let first = timeout(T, core.read_stream(CH)).await.unwrap();
    let second = timeout(T, core.read_stream(CH)).await.unwrap();
    assert_eq!(first.kind, Kind::Resize);
    assert_eq!(first.payload.as_slice(), &[120, 0, 40, 0]);
    assert_eq!(second.kind, Kind::Data);
    assert_eq!(second.payload.as_slice(), b"a");

    // Subsequent key while registered_grid == allocated sends DATA with no redundant RESIZE.
    pane.key(&key('b'));
    let third = timeout(T, core.read_stream(CH)).await.unwrap();
    assert_eq!(third.kind, Kind::Data);
    assert_eq!(third.payload.as_slice(), b"b");
    no_kind(&mut core, CH, &[Kind::Resize], 30).await;
}

#[tokio::test]
async fn empty_encoding_and_quiet_release_do_not_synthesize_resize_on_stale_grid() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.allocated(80, 24);
    pane.want_with_intent(Some(spec(Role::Active)), OpenIntent::PASSIVE);
    let (mut core, _params) = timeout(T, accept.recv()).await.unwrap().unwrap();
    core.read_hello().await;
    core.answer_hello(true, testcore::METHODS, &["quiet_human_release"])
        .await;
    let request = core.read_request().await;
    let mut result = testcore::attach_result(CH, testcore::minimal_terminal(), true);
    result["quiet_human_release"] = json!(true);
    core.reply(&request["id"], result).await;
    step_until_live(&mut pane, &mut rx).await;
    paint(&mut pane, &mut rx, &mut core, b"\x1b[=31uA").await;

    pane.allocate(110, 35, SizeIntent::Passive);
    // An empty key encoding (e.g. legacy release with no encoding) or quiet release
    // must never trigger a synthetic RESIZE.
    let mut rel = key('b');
    rel.input.mods = Mods::CTRL;
    rel.input.action = Action::Release;
    pane.key(&rel);
    let frame = read_kind(&mut core, CH, Kind::QuietHumanRelease).await;
    assert_eq!(frame.payload, b"\x1b[98;5:3u");
    no_kind(&mut core, CH, &[Kind::Resize, Kind::Data], 40).await;

    // Empty pre-encoded bytes also synthesize no RESIZE.
    pane.input_encoded(Vec::new());
    no_kind(&mut core, CH, &[Kind::Resize, Kind::Data], 40).await;
}

#[tokio::test]
async fn stale_grid_sync_preserves_fifo_order_behind_a_full_writer() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.allocated(80, 24);
    pane.want_with_intent(Some(spec(Role::Active)), OpenIntent::PASSIVE);
    let mut core = serve(&mut accept, true).await;
    step_until_live(&mut pane, &mut rx).await;
    paint(&mut pane, &mut rx, &mut core, b"ready").await;
    while !matches!(&pane.state, State::Live(live) if live.out.capacity() == OUT_QUEUE) {
        step(&mut pane, &mut rx).await;
    }
    pane.allocate(120, 40, SizeIntent::Passive);
    let State::Live(live) = &pane.state else {
        panic!("live")
    };
    for _ in 0..OUT_QUEUE {
        live.out
            .try_send(Out::Input(b"x".to_vec()))
            .unwrap_or_else(|_| panic!("fixture queue"));
    }
    pane.key(&key('k'));
    assert_eq!(pane.input_backlog().0, 1);
    let mut seen_x = 0usize;
    let mut saw_resize = false;
    timeout(T, async {
        loop {
            tokio::select! {
                ev = rx.recv() => {
                    pane.on_event(ev.expect("pane ev"), Instant::now());
                }
                frame = core.read_stream(CH) => {
                    match frame.kind {
                        Kind::Data if frame.payload == b"x" => seen_x += 1,
                        Kind::Resize => {
                            assert_eq!(seen_x, OUT_QUEUE, "resize must follow older queued input");
                            assert_eq!(frame.payload.as_slice(), &[120, 0, 40, 0]);
                            saw_resize = true;
                        }
                        Kind::Data if frame.payload == b"k" => {
                            assert!(saw_resize, "resize must precede the claiming key");
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }
    })
    .await
    .expect("fifo resize before input deadline");
}

#[tokio::test]
async fn passive_warm_fallbacks_preserve_passive_size_intent() {
    // 1. Incarnation mismatch on a passive warm open reopens cold while staying passive.
    let ticket = WarmVt {
        incarnation: (1700000000000, None),
    };
    let (mut pane, mut rx, mut accept) = rig();
    pane.expect_warm(Some(ticket));
    pane.want_with_intent(Some(spec(Role::Active)), OpenIntent::PASSIVE);
    let (mut first, p1) = timeout(T, accept.recv()).await.unwrap().unwrap();
    assert!(p1.resumed);
    assert_eq!(p1.history, 0);
    let mut replacement = testcore::minimal_terminal();
    replacement["created_ms"] = json!(1700000000009u64);
    first
        .serve_attach(testcore::attach_result(CH, replacement, true))
        .await;
    let (_second, p2) = timeout(T, async {
        loop {
            tokio::select! {
                ev = rx.recv() => pane.on_event(ev.unwrap(), Instant::now()),
                req = accept.recv() => return req.unwrap(),
            }
        }
    })
    .await
    .unwrap();
    assert!(
        p2.resumed,
        "cold reopen after warm mismatch must stay passive"
    );
    assert_eq!(p2.history, DEFAULT_ATTACH_HISTORY_LINES);

    // 2. Missing promised observer VT on first DATA reopens cold while staying passive.
    let (mut pane, mut rx, mut accept) = rig();
    pane.expect_warm(Some(ticket));
    pane.want_with_intent(Some(spec(Role::Active)), OpenIntent::PASSIVE);
    let (mut core, p1) = timeout(T, accept.recv()).await.unwrap().unwrap();
    assert!(p1.resumed);
    assert_eq!(p1.history, 0);
    core.serve_attach(testcore::attach_result(
        CH,
        testcore::minimal_terminal(),
        true,
    ))
    .await;
    step_until_live(&mut pane, &mut rx).await;
    core.send_stream(CH, Kind::Data, b"\x1b[H\x1b[2Jscreen")
        .await;
    let (_core2, p2) = timeout(T, async {
        loop {
            tokio::select! {
                ev = rx.recv() => pane.on_event(ev.unwrap(), Instant::now()),
                req = accept.recv() => return req.unwrap(),
            }
        }
    })
    .await
    .unwrap();
    assert!(p2.resumed, "missing-VT cold reopen must stay passive");
    assert_eq!(p2.history, DEFAULT_ATTACH_HISTORY_LINES);
}

#[tokio::test]
async fn take_control_sends_explicit_resize_even_when_registered_grid_matches() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.allocated(80, 24);
    pane.want_with_intent(Some(spec(Role::Active)), OpenIntent::PASSIVE);
    let mut core = serve(&mut accept, true).await;
    step_until_live(&mut pane, &mut rx).await;
    paint(&mut pane, &mut rx, &mut core, b"ready").await;

    // Another client owns 100x30 while our registered_grid is already 80x24.
    core.send_stream(CH, Kind::Resize, &[100, 0, 30, 0]).await;
    timeout(T, async {
        while !pane.has_size_mismatch() {
            step(&mut pane, &mut rx).await;
        }
    })
    .await
    .unwrap();

    pane.take_control();
    let resize = read_kind(&mut core, CH, Kind::Resize).await;
    assert_eq!(resize.payload.as_slice(), &[80, 0, 24, 0]);
}

#[tokio::test]
async fn claiming_allocate_at_same_grid_upgrades_passive_opening_attach() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.allocated(100, 30);
    pane.want_with_intent(Some(spec(Role::Active)), OpenIntent::PASSIVE);

    // While the passive attach is still Opening at (100, 30), a local creation
    // confirmation calls allocate(100, 30, Claim) at the exact same grid.
    pane.allocate(100, 30, SizeIntent::Claim);
    assert_eq!(pane.size_owned_grid(), Some(("t7", (100, 30))));

    let (mut core, params) = timeout(T, accept.recv()).await.unwrap().unwrap();
    assert!(params.resumed);
    assert_eq!((params.cols, params.rows), (100, 30));
    // Core replies with a smaller existing PTY grid (80x24).
    core.serve_attach(testcore::attach_result(
        CH,
        testcore::minimal_terminal(),
        true,
    ))
    .await;
    step_until_live(&mut pane, &mut rx).await;
    paint(&mut pane, &mut rx, &mut core, b"ready").await;

    // The upgraded attach must claim (100, 30) on the wire and mark ownership.
    let resize = read_kind(&mut core, CH, Kind::Resize).await;
    assert_eq!(resize.payload.as_slice(), &[100, 0, 30, 0]);
    assert_eq!(pane.size_owned_grid(), Some(("t7", (100, 30))));
    assert_eq!(pane.is_passive_size(), None);
}
