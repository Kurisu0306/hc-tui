//! Atomic initial-paint staging and cold-history paint-gate bounds.
//!
//! A cold `Terminal::paint` with thousands of styled scrollback lines can
//! easily exceed 256 KiB and arrive across dozens of wire chunks. Staging it
//! offscreen until `?9001h/l` (or bounded fallback) prevents progressive
//! history flushing on screen, preserves any retained screen across reconnects,
//! and avoids flashing blank on split warm repaints.

use super::*;

fn all_rows_text(vt: &hc_vt::Vt) -> String {
    let rows = vt.total_rows().unwrap();
    vt.screen_text_rows_range(0, rows)
        .unwrap()
        .iter()
        .map(|row| {
            row.cells
                .iter()
                .filter_map(|cell| cell.graphemes.first().and_then(|g| char::from_u32(*g)))
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

async fn raw_paint_at(
    pane: &mut Pane,
    rx: &mut mpsc::Receiver<PaneEv>,
    core: &mut FakeCore,
    bytes: &[u8],
    at: Instant,
) {
    core.send_stream(CH, Kind::Data, bytes).await;
    timeout(T, async {
        loop {
            let event = rx.recv().await.expect("pane event channel");
            let painted = matches!(
                &event,
                PaneEv::Out { generation, out: Output::Data(data) }
                if *generation == pane.generation && data.as_slice() == bytes
            );
            pane.on_event(event, at);
            if painted {
                break;
            }
        }
    })
    .await
    .expect("paint event deadline");
}

#[tokio::test]
async fn cold_core_history_paint_over_256_kib_stages_atomically_without_fallback() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.want(Some(spec(Role::Active)));
    let mut core = serve(&mut accept, true).await;
    step_until_live(&mut pane, &mut rx).await;

    // Build a realistic herdr-core Terminal::paint payload exceeding 256 KiB:
    // CAN + DECSTR + clear + styled scrollback + clear + active screen + ?9001l.
    let mut payload = b"\x18\x1b[!p\x1b[?2026l\x1b[H\x1b[2J".to_vec();
    for i in 0..5000 {
        payload.extend_from_slice(
            format!(
                "\x1b[38;2;180;200;220mhist-{i:04} styled scrollback row payload padding text\x1b[0m\r\n"
            )
            .as_bytes(),
        );
    }
    payload.extend_from_slice(&b"\n".repeat(25));
    payload.extend_from_slice(b"\x1b[H\x1b[2Jlive prompt> \x1b[?9001l");
    assert!(
        payload.len() > 350 * 1024,
        "fixture must exceed the 256 KiB legacy cap, got {} bytes",
        payload.len()
    );

    let chunks: Vec<&[u8]> = payload.chunks(16 * 1024).collect();
    assert!(chunks.len() > 20);
    for (idx, chunk) in chunks[..chunks.len() - 1].iter().enumerate() {
        raw_paint(&mut pane, &mut rx, &mut core, chunk).await;
        assert!(
            !pane.is_painted(),
            "cold core history paint released early at chunk {idx}"
        );
        assert!(
            !pane.has_fresh_paint(),
            "fresh paint signaled early at chunk {idx}"
        );
        assert!(
            pane.paint_fallback().is_none(),
            "cold core history paint must not trip fallback at chunk {idx}"
        );
        assert!(
            pane.vt_ref().is_none(),
            "mid-history frame must stay offscreen at chunk {idx}"
        );
    }

    raw_paint(&mut pane, &mut rx, &mut core, chunks.last().unwrap()).await;
    assert!(pane.is_painted());
    assert!(pane.has_fresh_paint());
    assert!(pane.paint_fallback().is_none());
    assert!(vt_text(&mut pane).contains("live prompt> "));
    let all = all_rows_text(pane.vt_ref().unwrap());
    assert!(
        all.contains("hist-0000"),
        "replayed scrollback must survive atomic promotion"
    );
}

#[tokio::test]
async fn cold_core_history_paint_extends_idle_deadline_while_streaming_and_caps_total_wait() {
    // Active streaming across > 200 ms must not trip fallback when chunks keep arriving.
    let (mut pane, mut rx, mut accept) = rig();
    pane.want(Some(spec(Role::Active)));
    let mut core = serve(&mut accept, true).await;
    step_until_live(&mut pane, &mut rx).await;

    let t0 = Instant::now();
    raw_paint_at(
        &mut pane,
        &mut rx,
        &mut core,
        b"\x18\x1b[!p\x1b[H\x1b[2Jrow 0\r\n",
        t0,
    )
    .await;
    for step_idx in 1..=5 {
        let now = t0 + Duration::from_millis(step_idx * 100);
        raw_paint_at(
            &mut pane,
            &mut rx,
            &mut core,
            format!("row {step_idx}\r\n").as_bytes(),
            now,
        )
        .await;
        assert!(
            !pane.is_painted(),
            "streaming cold paint timed out at {}ms",
            step_idx * 100
        );
        assert!(pane.paint_fallback().is_none());
        assert!(pane.vt_ref().is_none());
    }
    raw_paint_at(
        &mut pane,
        &mut rx,
        &mut core,
        b"\x1b[H\x1b[2Jdone\x1b[?9001l",
        t0 + Duration::from_millis(550),
    )
    .await;
    assert!(pane.is_painted());
    assert!(pane.paint_fallback().is_none());
    assert!(vt_text(&mut pane).contains("done"));

    // An inter-chunk SSH jitter pause well above 200 ms stays staged for a
    // confirmed core history replay, while an idle gap past
    // COLD_HISTORY_IDLE_DELAY still trips fallback and promotes the staged VT.
    let (mut idle_pane, mut idle_rx, mut idle_accept) = rig();
    idle_pane.want(Some(spec(Role::Active)));
    let mut idle_core = serve(&mut idle_accept, true).await;
    step_until_live(&mut idle_pane, &mut idle_rx).await;
    let t1 = Instant::now();
    raw_paint_at(
        &mut idle_pane,
        &mut idle_rx,
        &mut idle_core,
        b"\x18\x1b[!p\x1b[H\x1b[2Jidle partial",
        t1,
    )
    .await;
    let due = idle_pane.next_wake().expect("idle fallback deadline");
    assert_eq!(due, t1 + paint_gate::COLD_HISTORY_IDLE_DELAY);
    assert!(!idle_pane.fire_retry(t1 + Duration::from_millis(500)));
    assert!(!idle_pane.is_painted());
    assert!(!idle_pane.fire_retry(due - Duration::from_millis(1)));
    assert!(idle_pane.fire_retry(due));
    assert!(idle_pane.is_painted());
    assert_eq!(idle_pane.paint_fallback(), Some("paint marker omitted"));
    assert!(vt_text(&mut idle_pane).contains("idle partial"));

    // Endless trickling without ?9001 still hits the hard total ceiling.
    let (mut trickle_pane, mut trickle_rx, mut trickle_accept) = rig();
    trickle_pane.want(Some(spec(Role::Active)));
    let mut trickle_core = serve(&mut trickle_accept, true).await;
    step_until_live(&mut trickle_pane, &mut trickle_rx).await;
    let t2 = Instant::now();
    raw_paint_at(
        &mut trickle_pane,
        &mut trickle_rx,
        &mut trickle_core,
        b"\x18\x1b[!pt0",
        t2,
    )
    .await;
    let hard_cap = paint_gate::COLD_HISTORY_MAX_DELAY;
    let mut elapsed = Duration::from_millis(100);
    while elapsed < hard_cap {
        raw_paint_at(
            &mut trickle_pane,
            &mut trickle_rx,
            &mut trickle_core,
            b".",
            t2 + elapsed,
        )
        .await;
        assert!(
            !trickle_pane.is_painted(),
            "released before hard cap at {elapsed:?}"
        );
        elapsed += Duration::from_millis(100);
    }
    raw_paint_at(
        &mut trickle_pane,
        &mut trickle_rx,
        &mut trickle_core,
        b"end",
        t2 + hard_cap,
    )
    .await;
    assert!(trickle_pane.is_painted());
    assert_eq!(trickle_pane.paint_fallback(), Some("paint marker omitted"));
}

#[tokio::test]
async fn cold_reconnect_keeps_retained_screen_until_staged_paint_completes_or_drops() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.want(Some(spec(Role::Active)));
    let mut core1 = serve(&mut accept, true).await;
    step_until_live(&mut pane, &mut rx).await;
    paint(&mut pane, &mut rx, &mut core1, b"retained before drop").await;
    let retained_id = pane.vt().unwrap().id();

    drop(core1);
    while !matches!(pane.state, State::Down { .. }) {
        step(&mut pane, &mut rx).await;
    }
    pane.fire_retry(Instant::now() + Duration::from_secs(999));
    let mut core2 = serve(&mut accept, true).await;
    step_until_live(&mut pane, &mut rx).await;

    // First history chunk lands offscreen: the retained screen stays undisturbed.
    raw_paint(
        &mut pane,
        &mut rx,
        &mut core2,
        b"\x18\x1b[!p\x1b[H\x1b[2Jhistory flood line\r\n",
    )
    .await;
    assert_eq!(pane.vt().unwrap().id(), retained_id);
    assert!(vt_text(&mut pane).contains("retained before drop"));
    assert!(!vt_text(&mut pane).contains("history flood"));

    // Wire dies mid-replay: retained screen still survives intact.
    drop(core2);
    while !matches!(pane.state, State::Down { .. }) {
        step(&mut pane, &mut rx).await;
    }
    assert_eq!(pane.vt().unwrap().id(), retained_id);
    assert!(vt_text(&mut pane).contains("retained before drop"));

    // Next reconnect finishes its paint and swaps atomically.
    pane.fire_retry(Instant::now() + Duration::from_secs(999));
    let mut core3 = serve(&mut accept, true).await;
    step_until_live(&mut pane, &mut rx).await;
    raw_paint(
        &mut pane,
        &mut rx,
        &mut core3,
        b"\x18\x1b[!p\x1b[H\x1b[2Jreplayed hist\r\n",
    )
    .await;
    assert!(vt_text(&mut pane).contains("retained before drop"));
    raw_paint(
        &mut pane,
        &mut rx,
        &mut core3,
        &[
            b"\n".repeat(25).as_slice(),
            b"\x1b[H\x1b[2Jfresh after reconnect\x1b[?9001l",
        ]
        .concat(),
    )
    .await;
    assert_ne!(pane.vt().unwrap().id(), retained_id);
    assert!(vt_text(&mut pane).contains("fresh after reconnect"));
    assert!(all_rows_text(pane.vt_ref().unwrap()).contains("replayed hist"));
}

#[tokio::test]
async fn warm_core_paint_split_across_chunks_does_not_flash_blank_before_marker() {
    let (mut active, mut rx, _accept, mut core) = {
        let (mut pane, mut rx, mut accept) = rig();
        pane.want(Some(spec(Role::Active)));
        let mut core = serve(&mut accept, true).await;
        step_until_live(&mut pane, &mut rx).await;
        paint(&mut pane, &mut rx, &mut core, b"steady warm screen").await;
        (pane, rx, accept, core)
    };
    let mut history = Vec::new();
    for i in 0..40 {
        history.extend_from_slice(format!("kept-{i:02}\r\n").as_bytes());
    }
    history.extend_from_slice(b"steady warm screen");
    raw_paint(&mut active, &mut rx, &mut core, &history).await;
    let before_id = active.vt().unwrap().id();
    let before_rows = active.vt().unwrap().total_rows().unwrap();
    let retained = active.take_retained().expect("retained screen");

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

    // Chunk 1 carries the screen-clearing header without the replacement rows or ?9001l.
    raw_paint(
        &mut observer,
        &mut orx,
        &mut ocore,
        b"\x18\x1b[!p\x1b[?2026l\x1b[H\x1b[2J",
    )
    .await;
    assert!(!observer.has_fresh_paint());
    assert_eq!(observer.vt().unwrap().id(), before_id);
    assert!(
        vt_text(&mut observer).contains("steady warm screen"),
        "split warm paint must not erase the visible screen before ?9001"
    );

    // Chunk 2 closes the paint: the replacement lands atomically in the same VT.
    raw_paint(
        &mut observer,
        &mut orx,
        &mut ocore,
        b"updated warm screen\x1b[?9001l",
    )
    .await;
    assert!(observer.has_fresh_paint());
    assert_eq!(observer.vt().unwrap().id(), before_id);
    assert!(vt_text(&mut observer).contains("updated warm screen"));
    assert!(observer.vt().unwrap().total_rows().unwrap() >= before_rows);
}

#[tokio::test]
async fn live_sync_frame_and_clipboard_after_split_marker_stay_separated_from_paint() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.want(Some(spec(Role::Active)));
    let mut core = serve(&mut accept, true).await;
    step_until_live(&mut pane, &mut rx).await;

    // Paint-era OSC 52 plus a marker split across the chunk boundary.
    raw_paint(
        &mut pane,
        &mut rx,
        &mut core,
        b"\x18\x1b[!p\x1b[H\x1b[2J\x1b]52;c;b2xk\x07initial\x1b[?90",
    )
    .await;
    assert!(!pane.is_painted());
    assert!(pane.take_clipboard_writes().is_empty());

    // Closing the marker followed immediately by an open synchronized frame.
    raw_paint(
        &mut pane,
        &mut rx,
        &mut core,
        b"01l\x1b[?2026h\x1b[H\x1b[2Jhalf live",
    )
    .await;
    assert!(pane.is_painted());
    assert!(pane.take_clipboard_writes().is_empty());
    assert_eq!(
        vt_text(&mut pane).trim_end(),
        "initial",
        "live synchronized frame after ?9001l must stay held until 2026l"
    );

    raw_paint(
        &mut pane,
        &mut rx,
        &mut core,
        b" frame\x1b[?2026l\x1b]52;c;aGVsbG8=\x07",
    )
    .await;
    assert_eq!(vt_text(&mut pane).trim_end(), "half live frame");
    assert_eq!(pane.take_clipboard_writes(), vec![b"hello".to_vec()]);
}

#[tokio::test]
async fn late_host_facts_during_cold_staging_apply_to_promoted_vt() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.want(Some(spec(Role::Active)));
    let mut core = serve(&mut accept, true).await;
    step_until_live(&mut pane, &mut rx).await;

    raw_paint(&mut pane, &mut rx, &mut core, b"\x18\x1b[!pstaging").await;
    assert!(pane.vt_ref().is_none());

    let host_fg = Rgb {
        r: 210,
        g: 220,
        b: 230,
    };
    let mut host = HostFacts {
        cell_px: Some((11, 22)),
        ..HostFacts::default()
    };
    host.theme.foreground = Some(host_fg);
    pane.set_host_facts(host);

    raw_paint(&mut pane, &mut rx, &mut core, b"\x1b[16t\x1b[?9001l").await;
    assert_eq!(pane.vt().unwrap().cell_px(), (11, 22));
    assert_eq!(pane.paint().initial_fg, Some(host_fg));
    assert_eq!(
        read_kind(&mut core, CH, Kind::AutomaticInput).await.payload,
        b"\x1b[6;22;11t"
    );
}
