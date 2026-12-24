//! The loop's arm order is a contract: queued UI events always outrank
//! host replies and pane DATA (yet never starve the pane's writer), and
//! the startup host-reply storm folds
//! into one facts application. Same parked, injected transports as
//! `app_loop.rs` — no sockets or sessions.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use hc_proto::watch::{OpenRpc, OpenSub, WatchParams, Watcher};
use hc_tui::app::{App, Probe, UiEvent};
use hc_tui::host::HostReply;
use hc_vt::Rgb;
use ratatui::{Terminal, backend::TestBackend};
use tokio::sync::mpsc;

#[path = "common/loopcore.rs"]
mod loopcore;

fn app() -> (App, Arc<Probe>) {
    let rpc: OpenRpc = Arc::new(|| Box::pin(std::future::pending()));
    let sub: OpenSub = Arc::new(|_| Box::pin(std::future::pending()));
    let watcher = Watcher::with_openers(rpc, sub, WatchParams::default());
    let config = hc_tui::config::Config::default();
    let shell = hc_tui::chrome::ClientShellConfig::from_config(
        &config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    let probe = Arc::new(Probe::default());
    let app = App::new(
        watcher,
        Arc::new(|_| Box::pin(std::future::pending())),
        config.live_keybinds(),
        shell,
        probe.clone(),
    );
    (app, probe)
}

type Wires = (
    mpsc::Receiver<loopcore::fakecore::DuplexCore>,
    mpsc::Receiver<(
        loopcore::fakecore::DuplexCore,
        hc_proto::terminal::AttachParams,
    )>,
);

/// An app whose subscription and attaches run over fake-core wires.
fn wired_app() -> (App, Wires) {
    let (sub_tx, subs) = mpsc::channel(4);
    let (attach_tx, attaches) = mpsc::channel(8);
    let rpc: OpenRpc = Arc::new(|| Box::pin(std::future::pending()));
    let watcher = Watcher::with_openers(rpc, loopcore::sub_opens(sub_tx), WatchParams::default());
    let config = hc_tui::config::Config::default();
    let shell = hc_tui::chrome::ClientShellConfig::from_config(
        &config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    let app = App::new(
        watcher,
        loopcore::attach_opens(attach_tx),
        config.live_keybinds(),
        shell,
        Arc::new(Probe::default()),
    );
    (app, (subs, attaches))
}

/// t1 and t2 on tab "one", t1 focused — the snapshot publishes both, the
/// active pane plus observers and size leases attach: four conns, like
/// the app_loop off-tab test.
async fn connect<F: Future>(wires: Wires, run_fut: &mut Pin<Box<F>>) -> loopcore::Session {
    let session_task = tokio::spawn(async move {
        let (mut subs, mut attaches) = wires;
        loopcore::Session::connect(
            &mut subs,
            &mut attaches,
            4,
            serde_json::json!({
                "seq": 1,
                "terminals": [
                    loopcore::terminal_json("t1", "one", 1),
                    loopcore::terminal_json("t2", "one", 2),
                ],
            }),
        )
        .await
    });
    for _ in 0..200 {
        if session_task.is_finished() {
            return session_task.await.unwrap();
        }
        settle(run_fut, 1).await;
    }
    panic!("the session never connected")
}

/// Poll the run loop once: a single poll drains every armed source and
/// parks only when the `select!` has nothing left ready.
fn poll_once<F: Future>(run_fut: &mut Pin<Box<F>>) -> Poll<F::Output> {
    run_fut
        .as_mut()
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
}

/// Alternate scheduler yields and run polls `rounds` times — spawned
/// attach forwarders and the watcher task get their turns, and each
/// poll consumes everything queued so far.
async fn settle<F: Future>(run_fut: &mut Pin<Box<F>>, rounds: usize) {
    for _ in 0..rounds {
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
        assert!(
            matches!(poll_once(run_fut), Poll::Pending),
            "the run ended while its input source was still open"
        );
    }
}

/// The startup probe storm — OSC 10/11 plus `OSC 4;0..=255` — reaches
/// the loop as one queued burst. The reply arm must fold it into a
/// single facts application (at most two when a first reply pops
/// before the rest land), not one application per reply.
#[tokio::test]
async fn startup_host_reply_storm_batches_into_at_most_two_fact_updates() {
    let (mut app, probe) = app();
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let (ui_tx, mut ui) = mpsc::channel(8);
    let (reply_tx, mut replies) = mpsc::channel(300);
    let rgb = |v: u8| Rgb { r: v, g: v, b: v };
    for reply in std::iter::once(HostReply::Foreground(rgb(1)))
        .chain(std::iter::once(HostReply::Background(rgb(2))))
        .chain((0u16..=255).map(|i| HostReply::Palette(i as u8, rgb(i as u8))))
    {
        reply_tx.send(reply).await.unwrap();
    }
    let mut run_fut = Box::pin(app.run(&mut terminal, &mut ui, &mut replies));
    settle(&mut run_fut, 4).await;
    let applied = probe.host_facts.load(Ordering::Relaxed);
    assert!(
        (1..=2).contains(&applied),
        "the 258-reply storm applied host facts {applied} times"
    );
    // A palette entry the storm already carried is a no-op the second
    // time — proof its slot holds exactly that color.
    reply_tx.send(HostReply::Palette(7, rgb(7))).await.unwrap();
    settle(&mut run_fut, 2).await;
    assert_eq!(
        probe.host_facts.load(Ordering::Relaxed),
        applied,
        "re-applying an already-known palette entry was not a no-op"
    );
    drop(ui_tx);
    assert!(
        matches!(poll_once(&mut run_fut), Poll::Ready(Ok(()))),
        "closing the input source must end the run"
    );
}

/// Input priority is a contract: a Focus event enqueued behind an
/// off-tab DATA chunk and a queued host reply is still handled first,
/// every round — an unordered `select!` wins that race about once in
/// three rounds, so twelve rounds pin the bias down. Typed input
/// behind a DATA burst must reach the active wire without starving.
#[tokio::test]
async fn key_and_ui_events_precede_queued_host_replies_and_data_bursts() {
    let (mut app, wires) = wired_app();
    // The host-control tap: a gained focus re-queries the color scheme
    // ("focus"), a Dark/Light report re-queries colors ("theme"), and
    // forwarded pane BELs write raw bell bytes ("bell").
    let writes = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let sink = writes.clone();
    app.set_host_control(Box::new(move |bytes| {
        let tag = if bytes.starts_with(b"\x1b[?996n") {
            Some("focus")
        } else if bytes.starts_with(b"\x1b]10;?") {
            Some("theme")
        } else if bytes.iter().all(|b| *b == b'\x07') {
            Some("bell")
        } else {
            None
        };
        if let Some(tag) = tag {
            sink.lock().unwrap().push(tag);
        }
        Ok(())
    }));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let (ui_tx, mut ui) = mpsc::channel(8);
    let (reply_tx, mut replies) = mpsc::channel(8);
    let mut run_fut = Box::pin(app.run(&mut terminal, &mut ui, &mut replies));
    let mut session = connect(wires, &mut run_fut).await;
    session.move_to_tab("t2", "two", 2).await;
    // The `?9001` marker on t1's active wire releases its paint gate —
    // queued human input stays parked until it lands.
    session
        .send_data(session.active_wire("t1"), b"\x1b[?9001lt1 ready\r\n")
        .await;
    settle(&mut run_fut, 4).await;
    let t2_observe = session.wire("t2", true);
    for round in 0..12 {
        let start = writes.lock().unwrap().len();
        session.send_data(t2_observe, b"\x07").await;
        // Let the spawned attach task land the chunk in `pane_rx`
        // before the reply and the key press queue up behind it.
        for _ in 0..12 {
            tokio::task::yield_now().await;
        }
        reply_tx.send(HostReply::Light).await.unwrap();
        ui_tx.send(UiEvent::Focus(true)).await.unwrap();
        settle(&mut run_fut, 2).await;
        let log = writes.lock().unwrap();
        assert_eq!(
            &log[start..],
            ["focus", "theme", "bell"].as_slice(),
            "round {round} lost input priority: {:?}",
            &log[start..]
        );
    }
    // Typed text queued behind an off-tab burst still reaches the
    // focused terminal's wire — input priority without starvation.
    session.send_data(t2_observe, b"burst-1\r\n").await;
    session.send_data(t2_observe, b"burst-2\r\n").await;
    for _ in 0..12 {
        tokio::task::yield_now().await;
    }
    ui_tx.send(UiEvent::Text("k".into())).await.unwrap();
    let start = writes.lock().unwrap().len();
    settle(&mut run_fut, 2).await;
    let t1_active = session.active_wire("t1");
    session.expect_input(t1_active, b"k").await;
    assert!(
        writes.lock().unwrap()[start..].is_empty(),
        "an off-tab DATA burst wrote to the host terminal"
    );
    drop(ui_tx);
    // EOF the fake-core wires so shutdown detaches resolve without
    // waiting out the close deadline.
    drop(session);
    tokio::time::timeout(Duration::from_secs(30), &mut run_fut)
        .await
        .expect("closing the input source must end the run")
        .expect("run must exit cleanly");
}

/// A paste the host sent unbracketed (code-server after a reconnect)
/// arrives as one key per character, faster than the loop handles it.
/// Input outranks the pane's reports but must starve neither them nor
/// the writer task: the writer reports each send on the pane channel and
/// stops draining while those reports wait, and on the single-threaded
/// runtime it only runs when the loop lets it. Either way pending input
/// overflowed its bound ("Pending terminal input exceeded the bounded
/// queue") a few hundred keys in.
#[tokio::test]
async fn a_key_flood_does_not_starve_the_input_writer() {
    let (mut app, wires) = wired_app();
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    // The real reader's capacity.
    let (ui_tx, mut ui) = mpsc::channel(256);
    let (_reply_tx, mut replies) = mpsc::channel(8);
    let mut run_fut = Box::pin(app.run(&mut terminal, &mut ui, &mut replies));
    let mut session = connect(wires, &mut run_fut).await;
    let t1 = session.active_wire("t1");
    session.send_data(t1, b"\x1b[?9001lt1 ready\r\n").await;
    settle(&mut run_fut, 4).await;
    const KEYS: usize = 1500;
    let feeder = tokio::spawn(async move {
        for _ in 0..KEYS {
            ui_tx.send(UiEvent::Text("x".into())).await.ok()?;
        }
        Some(ui_tx)
    });
    while !feeder.is_finished() {
        settle(&mut run_fut, 1).await;
    }
    let ui_tx = feeder.await.unwrap().expect("the run stopped taking input");
    settle(&mut run_fut, 8).await;
    let mut typed = 0;
    while typed < KEYS {
        let payload = tokio::time::timeout(Duration::from_secs(5), session.next_input(t1))
            .await
            .unwrap_or_else(|_| panic!("only {typed} of {KEYS} keys reached the program"));
        typed += payload.iter().filter(|b| **b == b'x').count();
    }
    assert_eq!(typed, KEYS);
    drop(ui_tx);
    drop(session);
    tokio::time::timeout(Duration::from_secs(30), &mut run_fut)
        .await
        .expect("closing the input source must end the run")
        .expect("run must exit cleanly");
}

/// Forwarded `1003` motion (including repeated same-cell events) and `1006`
/// wheel bursts over a tracking pane must deliver every SGR report verbatim
/// in order, trigger zero unnecessary redraws, and still service queued pane
/// DATA fairly during sustained input.
#[tokio::test]
async fn tracked_mouse_burst_skips_redraws_preserves_every_report_and_keeps_pane_fairness() {
    use hc_tui::raw_events::{Decoded, events_from_framed_chunks};

    let (sub_tx, subs) = mpsc::channel(4);
    let (attach_tx, attaches) = mpsc::channel(8);
    let rpc: OpenRpc = Arc::new(|| Box::pin(std::future::pending()));
    let watcher = Watcher::with_openers(rpc, loopcore::sub_opens(sub_tx), WatchParams::default());
    let config = hc_tui::config::Config::default();
    let shell = hc_tui::chrome::ClientShellConfig::from_config(
        &config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    let probe = Arc::new(Probe::default());
    let mut app = App::new(
        watcher,
        loopcore::attach_opens(attach_tx),
        config.live_keybinds(),
        shell,
        probe.clone(),
    );
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let (ui_tx, mut ui) = mpsc::channel(128);
    let (_reply_tx, mut replies) = mpsc::channel(8);
    let mut run_fut = Box::pin(app.run(&mut terminal, &mut ui, &mut replies));

    let session_task = tokio::spawn(async move {
        let mut subs = subs;
        let mut attaches = attaches;
        loopcore::Session::connect(
            &mut subs,
            &mut attaches,
            2,
            serde_json::json!({
                "seq": 1,
                "terminals": [loopcore::terminal_json("t1", "one", 1)],
            }),
        )
        .await
    });
    let mut session = {
        let mut connected = None;
        for _ in 0..200 {
            if session_task.is_finished() {
                connected = Some(session_task.await.unwrap());
                break;
            }
            settle(&mut run_fut, 1).await;
        }
        connected.expect("the session never connected")
    };
    let t1_active = session.active_wire("t1");
    // Enable ?1003 any-event motion + ?1006 SGR mouse reporting on t1.
    session
        .send_data(t1_active, b"\x1b[?9001l\x1b[?1003;1006ht1 tracking\r\n")
        .await;
    settle(&mut run_fut, 4).await;
    // Let the 16.7ms draw window expire so any accidental dirty mark would draw immediately.
    tokio::time::sleep(Duration::from_millis(25)).await;
    settle(&mut run_fut, 2).await;

    let draws_before = probe.draws.load(Ordering::Relaxed);
    let parse = |raw: &[u8]| -> UiEvent {
        let Decoded::Ui(ev) = events_from_framed_chunks(vec![raw.to_vec()])
            .pop()
            .expect("mouse event")
        else {
            panic!("expected UiEvent");
        };
        ev
    };

    // Pane starts to the right of the 25-col sidebar (col >= 28, row >= 3).
    // Send repeated same-cell 1003 moves + 1006 wheel ticks (40 events > INPUT_BATCH_LIMIT=32).
    let mut expected_reports = Vec::new();
    for i in 0..20 {
        // Repeated same-cell motion report (35 = 32 motion + 3 no button) at host (40, 10).
        ui_tx.send(parse(b"\x1b[<35;40;10M")).await.unwrap();
        // Wheel up (64) and down (65) alternating.
        let wheel = if i % 2 == 0 {
            b"\x1b[<64;40;10M"
        } else {
            b"\x1b[<65;40;10M"
        };
        ui_tx.send(parse(wheel)).await.unwrap();
        expected_reports.push(35u8);
        expected_reports.push(if i % 2 == 0 { 64 } else { 65 });
    }
    // Also queue a key boundary after the mouse burst to prove boundary preservation.
    ui_tx.send(UiEvent::Text("Z".into())).await.unwrap();

    // First settle only the mouse burst before the key draws? All 41 are queued;
    // check mouse-only zero-redraw first by sending a second mouse-only burst after!
    settle(&mut run_fut, 6).await;

    // Collect all bytes forwarded to the fake core and verify every single report landed in order.
    let mut received = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while !received.ends_with(b"Z") {
        let chunk = tokio::time::timeout_at(deadline, session.next_input(t1_active))
            .await
            .expect("all mouse reports + trailing key must reach the core");
        received.extend_from_slice(&chunk);
    }
    let text = String::from_utf8(received).expect("ASCII SGR + Z");
    let mut codes = Vec::new();
    for part in text.split("\x1b[<").skip(1) {
        let code: u8 = part.split(';').next().unwrap().parse().unwrap();
        codes.push(code);
    }
    assert_eq!(
        codes, expected_reports,
        "every repeated 1003 motion and wheel tick must arrive verbatim in order"
    );

    // Let any draw from `Z` finish, then wait past one 16.7ms frame slot so
    // any accidental dirty mark would draw immediately.
    tokio::time::sleep(Duration::from_millis(25)).await;
    settle(&mut run_fut, 2).await;
    tokio::time::sleep(Duration::from_millis(25)).await;
    let settled_draws = probe.draws.load(Ordering::Relaxed);
    let settled_input_marks = probe.dirty_marks[1].load(Ordering::Relaxed);
    assert!(settled_draws >= draws_before);
    for _ in 0..16 {
        ui_tx.send(parse(b"\x1b[<35;40;10M")).await.unwrap();
        ui_tx.send(parse(b"\x1b[<64;40;10M")).await.unwrap();
    }
    settle(&mut run_fut, 4).await;
    assert_eq!(
        probe.dirty_marks[1].load(Ordering::Relaxed),
        settled_input_marks,
        "pass-through mouse moves and wheels must not mark the scheduler dirty"
    );
    assert_eq!(
        probe.draws.load(Ordering::Relaxed),
        settled_draws,
        "pass-through mouse moves and wheels must not trigger client redraws"
    );

    // Sustained mouse burst (> 32 events) + queued pane DATA: fairness slice
    // services and paints the DATA during the input turn without starvation.
    session.send_data(t1_active, b"FAIR-DATA-MARKER").await;
    for _ in 0..40 {
        ui_tx.send(parse(b"\x1b[<35;40;10M")).await.unwrap();
    }
    settle(&mut run_fut, 4).await;
    assert!(
        probe.draws.load(Ordering::Relaxed) > settled_draws,
        "pane DATA must still be serviced and painted during a sustained mouse burst"
    );

    drop(ui_tx);
    drop(session);
    tokio::time::timeout(Duration::from_secs(30), &mut run_fut)
        .await
        .expect("closing the input source must end the run")
        .expect("run must exit cleanly");
    drop(run_fut);
    let screen: String = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .map(|c| c.symbol())
        .collect();
    assert!(
        screen.contains("FAIR-DATA-MARKER"),
        "expected FAIR-DATA-MARKER on screen"
    );
}
