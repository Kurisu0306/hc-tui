//! Shift+left-button local selection inside tiled mouse-reporting panes
//! and boundary precision across soft wraps and CJK wide cells.
use super::*;
use crate::testcore;
use hc_proto::frame::Kind;
use hc_vt::{Action, Key, Mods};
use input::{MouseButton, MouseEventKind, MouseInput};
use std::sync::Mutex;
use std::time::Duration;

fn capture_host(app: &mut App) -> Arc<Mutex<Vec<u8>>> {
    let out = Arc::new(Mutex::new(Vec::new()));
    let sink = out.clone();
    app.host_control = Box::new(move |bytes| {
        sink.lock().unwrap().extend_from_slice(bytes);
        Ok(())
    });
    out
}

fn mouse(kind: MouseEventKind, col: u16, row: u16, mods: Mods) -> MouseInput {
    MouseInput {
        kind,
        col,
        row,
        mods,
        sgr_position: None,
    }
}

fn pane_hit(app: &App, id: &str) -> crate::chrome::render::PaneHit {
    app.hit_map
        .panes
        .iter()
        .find(|hit| hit.pane_id == id)
        .cloned()
        .expect("pane hit exists")
}

fn shift_drag(app: &mut App, from: (u16, u16), to: (u16, u16), release_mods: Mods) {
    app.on_mouse(mouse(
        MouseEventKind::Down(MouseButton::Left),
        from.0,
        from.1,
        Mods::SHIFT,
    ));
    app.on_mouse(mouse(
        MouseEventKind::Drag(MouseButton::Left),
        to.0,
        to.1,
        release_mods,
    ));
    app.on_mouse(mouse(
        MouseEventKind::Up(MouseButton::Left),
        to.0,
        to.1,
        release_mods,
    ));
}

async fn assert_no_wire_frame(core: &mut testcore::FakeCore, phase: &str) {
    if let Ok(frame) = tokio::time::timeout(Duration::from_millis(30), core.read_frame()).await {
        panic!(
            "unexpected wire frame sent to child ({phase}): ch={} kind={:?} payload={:?}",
            frame.channel,
            frame.kind,
            String::from_utf8_lossy(&frame.payload)
        );
    }
}

#[tokio::test]
async fn shift_drag_selects_inside_a_mouse_tracking_pane() {
    let mut app = app_with(&["t1"]);
    app.shell.sidebar_start_collapsed = true;
    let out = capture_host(&mut app);
    let mut requests = super::pane_cache::with_openers(&mut app);
    super::pane_cache::visit(&mut app, "t1");
    draw_to(&mut app, 80, 24);

    let (core, params) = super::pane_cache::next_attach(&mut app, &mut requests).await;
    let mut core = super::pane_cache::serve(core, &params, 1).await;
    // Claim ownership of pre-existing `t1` and acknowledge its resize so
    // `live.core_grid` matches `allocated` and no "take control" toast covers
    // the pane's top-right cells.
    super::pane_cache::drive_until(&mut app, |app| app.pane.is_passive_size().is_some()).await;
    app.pane.take_control();
    let resize_payload = tokio::time::timeout(testcore::DEADLINE, async {
        loop {
            tokio::select! {
                frame = core.read_stream(1) => {
                    if frame.kind == Kind::Resize {
                        return frame.payload;
                    }
                }
                ev = app.pane_rx.recv() => {
                    app.pane_event(ev.expect("pane event"), Instant::now());
                }
            }
        }
    })
    .await
    .expect("initial resize deadline");
    core.send_stream(1, Kind::Resize, &resize_payload).await;
    core.send_stream(
        1,
        Kind::Data,
        b"\x1b[?9001l\x1b[?1002;1006halice@host-a:/home/user",
    )
    .await;
    super::pane_cache::drive_until(&mut app, |app| {
        app.pane.has_fresh_paint()
            && app.pane.notice().is_none()
            && app.pane.vt_ref().is_some_and(|vt| vt.mouse_tracking())
    })
    .await;
    draw_to(&mut app, 80, 24);
    assert_eq!(app.take_control_hit, ratatui::layout::Rect::default());
    while let Ok(ev) = app.pane_rx.try_recv() {
        app.pane_event(ev, Instant::now());
    }
    while let Ok(frame) = tokio::time::timeout(Duration::from_millis(30), core.read_frame()).await {
        assert!(
            matches!(frame.kind, Kind::Focus | Kind::Credit),
            "unexpected setup frame: {frame:?}"
        );
    }
    out.lock().unwrap().clear();
    let r = pane_hit(&app, "t1").inner_rect;

    // 1. Shift+drag selects & copies locally, even when Shift lifts before Up.
    shift_drag(&mut app, (r.x, r.y), (r.x + 11, r.y), Mods::NONE);
    assert_no_wire_frame(&mut core, "after shift_drag").await;
    let osc = crate::selection::osc52_sequence(b"alice@host-a");
    assert!(
        String::from_utf8_lossy(&out.lock().unwrap()).contains(&osc),
        "expected OSC 52 copy for alice@host-a"
    );

    // 2. Unshifted left-drag still forwards exact SGR packets over the live wire.
    app.on_mouse(mouse(
        MouseEventKind::Down(MouseButton::Left),
        r.x,
        r.y,
        Mods::NONE,
    ));
    app.on_mouse(mouse(
        MouseEventKind::Drag(MouseButton::Left),
        r.x + 2,
        r.y,
        Mods::NONE,
    ));
    app.on_mouse(mouse(
        MouseEventKind::Up(MouseButton::Left),
        r.x + 2,
        r.y,
        Mods::NONE,
    ));
    let mut input_bytes = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while !String::from_utf8_lossy(&input_bytes).contains("\x1b[<0;3;1m") {
        let frame = tokio::time::timeout_at(deadline, core.read_stream(1))
            .await
            .unwrap_or_else(|_| {
                panic!(
                    "timed out waiting for SGR release; got {:?}",
                    String::from_utf8_lossy(&input_bytes)
                )
            });
        if matches!(frame.kind, Kind::Data | Kind::QuietHumanRelease) {
            input_bytes.extend_from_slice(&frame.payload);
        }
    }
    assert_eq!(
        String::from_utf8_lossy(&input_bytes),
        "\x1b[<0;1;1M\x1b[<32;3;1M\x1b[<0;3;1m"
    );

    // 3. copy_on_select = false keeps highlight in reporting pane; plain Shift+click clears it
    // without copying or forwarding, and Ctrl+C copies once and clears.
    out.lock().unwrap().clear();
    app.shell.copy_on_select = false;
    shift_drag(&mut app, (r.x + 6, r.y), (r.x + 11, r.y), Mods::NONE);
    assert!(app.selection.as_ref().is_some_and(|s| s.is_visible()));
    assert!(out.lock().unwrap().is_empty());

    app.on_mouse(mouse(
        MouseEventKind::Down(MouseButton::Left),
        r.x,
        r.y,
        Mods::SHIFT,
    ));
    app.on_mouse(mouse(
        MouseEventKind::Up(MouseButton::Left),
        r.x,
        r.y,
        Mods::NONE,
    ));
    assert!(app.selection.is_none());
    assert!(out.lock().unwrap().is_empty());

    shift_drag(&mut app, (r.x + 6, r.y), (r.x + 11, r.y), Mods::NONE);
    assert!(app.selection.as_ref().is_some_and(|s| s.is_visible()));
    assert!(out.lock().unwrap().is_empty());
    let rendered = draw_to(&mut app, 80, 24);
    let buf = rendered.buffer();
    assert_ne!(buf[(r.x + 6, r.y)].style(), buf[(r.x, r.y)].style());
    for col in r.x + 6..=r.x + 11 {
        assert_eq!(buf[(col, r.y)].style(), buf[(r.x + 6, r.y)].style());
    }
    app.on_key(term_key(Key::Char('c'), Mods::CTRL, Action::Press), 80);
    assert!(app.selection.is_none());
    let host_osc = crate::selection::osc52_sequence(b"host-a");
    assert!(
        out.lock()
            .unwrap()
            .windows(host_osc.len())
            .any(|w| w == host_osc.as_bytes()),
        "Ctrl+C must copy active highlight"
    );
    assert_no_wire_frame(&mut core, "after ctrl_c").await;
}

#[tokio::test]
async fn selection_is_precise_across_soft_wraps_and_wide_cells() {
    let mut app = app_with(&["t1"]);
    app.shell.sidebar_start_collapsed = true;
    app.open_attach = Arc::new(|_| Box::pin(std::future::pending()));
    app.pane = pane::Pane::new(app.pane_tx.clone(), app.open_attach.clone());
    app.reconcile_published_view();
    app.focus_pane("t1".into());
    draw_to(&mut app, 32, 12);
    let r = pane_hit(&app, "t1").inner_rect;
    assert!(r.width >= 20, "inner width must fit test fixture lines");

    let mut vt = hc_vt::Vt::new(r.width, r.height, 4096);
    let wrapped_line = format!("{}_tail", "a".repeat(usize::from(r.width) - 2));
    vt.feed(b"\x1b[?1002;1006h");
    vt.feed(b"alice@host-a /home/user\r\n");
    vt.feed(wrapped_line.as_bytes());
    vt.feed(b"\r\n");
    vt.feed("日本a語test\r\n".as_bytes());
    app.pane.install_vt(vt);
    draw_to(&mut app, 32, 12);
    let out = capture_host(&mut app);

    // 1. Partial single line inside reporting pane.
    shift_drag(&mut app, (r.x + 6, r.y), (r.x + 11, r.y), Mods::NONE);
    assert_eq!(
        *out.lock().unwrap(),
        crate::selection::osc52_sequence(b"host-a").as_bytes()
    );

    // 2. Soft-wrapped logical line joins without inserting a newline at wrap column.
    out.lock().unwrap().clear();
    shift_drag(&mut app, (r.x, r.y + 1), (r.x + 2, r.y + 2), Mods::NONE);
    assert_eq!(
        *out.lock().unwrap(),
        crate::selection::osc52_sequence(wrapped_line.as_bytes()).as_bytes()
    );

    // 3. CJK wide characters stay whole across leading/trailing half cells.
    out.lock().unwrap().clear();
    shift_drag(&mut app, (r.x, r.y + 3), (r.x + 6, r.y + 3), Mods::NONE);
    assert_eq!(
        *out.lock().unwrap(),
        crate::selection::osc52_sequence("日本a語".as_bytes()).as_bytes()
    );

    out.lock().unwrap().clear();
    shift_drag(&mut app, (r.x + 1, r.y + 3), (r.x + 5, r.y + 3), Mods::NONE);
    assert_eq!(
        *out.lock().unwrap(),
        crate::selection::osc52_sequence("日本a語".as_bytes()).as_bytes()
    );
    assert_eq!(app.pane.input_backlog(), (0, 0));
}
