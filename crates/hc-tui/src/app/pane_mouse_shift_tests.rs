//! Unit and routing tests for Shift+left-button local selection bypass in tiled mouse-reporting panes.
use super::*;
use hc_proto::watch::{DocKey, Document, WatchParams, Watcher};
use ratatui::{Terminal, backend::TestBackend};
use std::sync::{Arc, Mutex};

const L_DOWN: MouseEventKind = MouseEventKind::Down(MouseButton::Left);
const L_DRAG: MouseEventKind = MouseEventKind::Drag(MouseButton::Left);
const L_UP: MouseEventKind = MouseEventKind::Up(MouseButton::Left);

fn mouse_vt(seq: &[u8], text: &str) -> hc_vt::Vt {
    let mut vt = hc_vt::Vt::new(60, 10, 4096);
    vt.set_cell_px(10, 20);
    vt.feed(text.as_bytes());
    vt.feed(seq);
    vt
}

fn draw_app(app: &mut App, w: u16, h: u16) {
    app.area = (w, h);
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| super::super::super::draw::draw(app, f, std::time::Instant::now()))
        .unwrap();
}

fn routing_app(ids: &[&str], seq: &[u8], text: &str) -> (App, Arc<Mutex<Vec<u8>>>) {
    routing_app_with(ids, &|| mouse_vt(seq, text), |_| {})
}

/// `routing_app` with the VT each pane starts with and a hook to adjust
/// the shell config before the app is built.
pub(super) fn routing_app_with(
    ids: &[&str],
    make_vt: &dyn Fn() -> hc_vt::Vt,
    configure: impl FnOnce(&mut super::super::super::ClientShellConfig),
) -> (App, Arc<Mutex<Vec<u8>>>) {
    let watcher = Watcher::with_openers(
        Arc::new(|| Box::pin(std::future::pending())),
        Arc::new(|_| Box::pin(std::future::pending())),
        WatchParams::default(),
    );
    let open: super::super::super::OpenAttach = Arc::new(|_| Box::pin(std::future::pending()));
    let config = crate::config::Config::default();
    let mut shell = super::super::super::ClientShellConfig::from_config(
        &config,
        None,
        None,
        Default::default(),
    );
    shell.sidebar_start_collapsed = true;
    configure(&mut shell);
    let mut app = App::new(
        watcher,
        open,
        config.live_keybinds(),
        shell,
        Default::default(),
    );
    let host_out = Arc::new(Mutex::new(Vec::new()));
    let sink = host_out.clone();
    app.host_control = Box::new(move |b| {
        sink.lock().unwrap().extend_from_slice(b);
        Ok(())
    });
    let terms = ids
        .iter()
        .map(|id| crate::sidebar::fixture::term(id))
        .collect();
    app.view = crate::sidebar::fixture::view(terms, vec![]);
    app.reconcile_published_view();
    app.focused = Some(ids[0].into());
    app.refresh_projection();
    if ids.len() == 2 {
        let key = crate::project::layout_key(
            None,
            app.projection.snapshot.focused_tab_id.as_ref().unwrap(),
        );
        let value = serde_json::json!({
            "schema": 1, "focus": ids[0],
            "tabs": { key: { "root": {
                "type": "split", "vertical": true, "ratio": 0.5,
                "first": { "type": "pane", "terminal": ids[0] },
                "second": { "type": "pane", "terminal": ids[1] }
            }}}
        });
        let doc = Document {
            value,
            version: 2,
            ..Default::default()
        };
        app.view.documents_mut().insert(
            DocKey {
                machine: None,
                name: "hc-tui".into(),
            },
            Arc::new(doc),
        );
        app.reconcile_published_view();
    }
    app.sync_target();
    app.pane.install_vt(make_vt());
    app.sync_observers();
    for id in &ids[1..] {
        if let Some(obs) = app.observers.get_mut(*id) {
            obs.install_vt(make_vt());
        }
    }
    draw_app(&mut app, 80, 24);
    host_out.lock().unwrap().clear();
    (app, host_out)
}

fn ev(
    kind: MouseEventKind,
    col: u16,
    row: u16,
    mods: Mods,
) -> super::super::super::input::MouseInput {
    super::super::super::input::MouseInput {
        kind,
        col,
        row,
        mods,
        sgr_position: None,
    }
}

fn hit(app: &App, id: &str) -> PaneHit {
    app.hit_map
        .panes
        .iter()
        .find(|p| p.pane_id == id)
        .cloned()
        .unwrap()
}

fn backlog(app: &App) -> usize {
    app.pane.input_backlog().0
        + app
            .observers
            .values()
            .map(|o| o.input_backlog().0)
            .sum::<usize>()
}

#[tokio::test]
async fn plain_and_shift_left_bypass_reporting_for_local_selection() {
    let (mut app, _) = routing_app_with(
        &["t1"],
        &|| mouse_vt(b"\x1b[?1000;1006h", "alice@host-a"),
        |shell| shell.select_reporting_panes = true,
    );
    let r = hit(&app, "t1").inner_rect;
    assert!(
        !app.route_pane_mouse(ev(L_DOWN, r.x + 1, r.y, Mods::SHIFT))
            .is_handled()
    );
    assert_eq!(backlog(&app), 0);
    assert!(app.pane_mouse_gesture.is_none());

    assert!(
        app.route_pane_mouse(ev(L_DOWN, r.x + 1, r.y, Mods::NONE))
            .is_handled()
    );
    assert_eq!(backlog(&app), 0);
    assert!(app.pane_mouse_gesture.is_some());
    app.route_pane_mouse(ev(L_UP, r.x + 1, r.y, Mods::NONE));
    assert_eq!(backlog(&app), 2);
    assert!(app.pane_mouse_gesture.is_none());
}

#[tokio::test]
async fn plain_left_still_forwards_by_default() {
    let (mut app, _) = routing_app(&["t1"], b"\x1b[?1000;1006h", "alice@host-a");
    let r = hit(&app, "t1").inner_rect;
    assert!(
        app.route_pane_mouse(ev(L_DOWN, r.x + 1, r.y, Mods::NONE))
            .is_handled()
    );
    assert_eq!(app.pane.input_backlog(), (1, 0));
    assert!(app.pane_mouse_gesture.is_some());
}

#[tokio::test]
async fn opt_in_plain_drag_selects_and_copies_without_child_packets() {
    let (mut app, host_out) = routing_app_with(
        &["t1"],
        &|| mouse_vt(b"\x1b[?1000;1006h", "hello world"),
        |shell| shell.select_reporting_panes = true,
    );
    let r = hit(&app, "t1").inner_rect;
    app.on_mouse(ev(L_DOWN, r.x, r.y, Mods::NONE));
    app.on_mouse(ev(L_DRAG, r.x + 4, r.y, Mods::NONE));
    app.on_mouse(ev(L_UP, r.x + 4, r.y, Mods::NONE));
    assert_eq!(backlog(&app), 0);
    assert_eq!(
        *host_out.lock().unwrap(),
        crate::selection::osc52_sequence(b"hello").as_bytes()
    );
}

#[tokio::test]
async fn deferred_click_cancellation_sends_no_packets() {
    let (mut app, _) = routing_app_with(
        &["t1"],
        &|| mouse_vt(b"\x1b[?1000;1006h", "hello"),
        |shell| shell.select_reporting_panes = true,
    );
    let r = hit(&app, "t1").inner_rect;
    app.on_mouse(ev(L_DOWN, r.x, r.y, Mods::NONE));
    app.release_pane_mouse();
    assert_eq!(backlog(&app), 0);
    assert!(app.pane_mouse_gesture.is_none());
}

#[tokio::test]
async fn same_cell_pixel_jitter_preserves_a_deferred_click() {
    let (mut app, _) = routing_app_with(
        &["t1"],
        &|| mouse_vt(b"\x1b[?1000;1016h", "hello"),
        |shell| shell.select_reporting_panes = true,
    );
    let r = hit(&app, "t1").inner_rect;
    app.route_pane_mouse(ev(L_DOWN, r.x, r.y, Mods::NONE));
    app.route_pane_mouse(ev(L_DRAG, r.x, r.y, Mods::NONE));
    assert!(app.pane_mouse_gesture.is_some());
    assert_eq!(backlog(&app), 0);
    app.route_pane_mouse(ev(L_UP, r.x, r.y, Mods::NONE));
    assert_eq!(backlog(&app), 2);
}

#[tokio::test]
async fn generation_change_cancels_deferred_drag() {
    let (mut app, _) = routing_app_with(
        &["t1"],
        &|| mouse_vt(b"\x1b[?1000;1006h", "hello"),
        |shell| shell.select_reporting_panes = true,
    );
    let r = hit(&app, "t1").inner_rect;
    app.on_mouse(ev(L_DOWN, r.x, r.y, Mods::NONE));
    app.invalidate_pending_pane_gesture_for_test();
    app.on_mouse(ev(L_DRAG, r.x + 4, r.y, Mods::NONE));
    assert!(app.selection.is_none());
    assert_eq!(backlog(&app), 0);
}

#[tokio::test]
async fn opt_in_drag_retains_highlight_when_copy_is_disabled() {
    let (mut app, _) = routing_app_with(
        &["t1"],
        &|| mouse_vt(b"\x1b[?1000;1006h", "hello world"),
        |shell| {
            shell.select_reporting_panes = true;
            shell.copy_on_select = false;
        },
    );
    let r = hit(&app, "t1").inner_rect;
    app.on_mouse(ev(L_DOWN, r.x, r.y, Mods::NONE));
    app.on_mouse(ev(L_DRAG, r.x + 4, r.y, Mods::NONE));
    app.on_mouse(ev(L_UP, r.x + 4, r.y, Mods::NONE));
    assert!(app.selection.is_some());
    assert_eq!(backlog(&app), 0);
}

#[tokio::test]
async fn shift_left_focuses_unfocused_pane_without_sending_or_clearing() {
    let (mut app, host_out) = routing_app(&["t1", "t2"], b"\x1b[?1000;1006h", "alice@host-a");
    assert_eq!(app.focused.as_deref(), Some("t1"));
    let r2 = hit(&app, "t2").inner_rect;
    app.on_mouse(ev(L_DOWN, r2.x + 1, r2.y, Mods::SHIFT));
    assert_eq!(app.focused.as_deref(), Some("t2"));
    assert_eq!(
        app.active_selection_pane().map(|h| h.pane_id),
        Some("t2".into())
    );
    assert_eq!(backlog(&app), 0);

    app.on_mouse(ev(L_DRAG, r2.x + 5, r2.y, Mods::NONE));
    app.on_mouse(ev(L_UP, r2.x + 5, r2.y, Mods::NONE));
    assert_eq!(backlog(&app), 0);
    let osc = String::from_utf8_lossy(&host_out.lock().unwrap()).into_owned();
    assert!(osc.contains("\x1b]52;c;"), "expected OSC 52 copy: {osc:?}");
}

#[tokio::test]
async fn other_modifiers_and_buttons_remain_unchanged() {
    let (mut app, _) = routing_app(&["t1"], b"\x1b[?1000;1006h", "alice@host-a");
    let r = hit(&app, "t1").inner_rect;
    for (btn, mods, label) in [
        (MouseButton::Middle, Mods::SHIFT, "Shift+Middle"),
        (MouseButton::Left, Mods::CTRL, "Ctrl+Left"),
        (
            MouseButton::Left,
            Mods::ALT.union(Mods::SHIFT),
            "Alt+Shift+Left",
        ),
        (
            MouseButton::Left,
            Mods::CTRL.union(Mods::SHIFT),
            "Ctrl+Shift+Left",
        ),
    ] {
        let before = app.pane.input_backlog().0;
        let down = MouseEventKind::Down(btn);
        let up = MouseEventKind::Up(btn);
        assert!(
            app.route_pane_mouse(ev(down, r.x + 1, r.y, mods))
                .is_handled(),
            "{label}"
        );
        assert_eq!(app.pane.input_backlog().0, before + 1, "{label} down");
        assert!(
            app.route_pane_mouse(ev(up, r.x + 1, r.y, mods))
                .is_handled(),
            "{label} up"
        );
        assert_eq!(app.pane.input_backlog().0, before + 2, "{label} up");
        assert!(
            app.pane_mouse_gesture.is_none(),
            "{label} release clears gesture"
        );
    }
    let before = app.pane.input_backlog().0;
    let r_down = MouseEventKind::Down(MouseButton::Right);
    let r_up = MouseEventKind::Up(MouseButton::Right);
    assert!(
        !app.route_pane_mouse(ev(r_down, r.x + 1, r.y, Mods::SHIFT))
            .is_handled()
    );
    assert_eq!(app.pane.input_backlog().0, before);

    app.shell.right_click_passthrough_modifiers = Some(Mods::SHIFT);
    assert!(
        app.route_pane_mouse(ev(r_down, r.x + 1, r.y, Mods::SHIFT))
            .is_handled()
    );
    assert!(
        app.route_pane_mouse(ev(r_up, r.x + 1, r.y, Mods::SHIFT))
            .is_handled()
    );
    assert_eq!(app.pane.input_backlog().0, before + 2);
    assert!(app.pane_mouse_gesture.is_none());
    assert!(
        !app.route_pane_mouse(ev(L_DOWN, r.x + 1, r.y, Mods::SHIFT))
            .is_handled()
    );
    assert_eq!(app.pane.input_backlog().0, before + 2);
}

#[tokio::test]
async fn mid_drag_shift_release_and_plain_click_emit_zero_packets() {
    let (mut app, host_out) = routing_app(&["t1"], b"\x1b[?1002;1006h", "host-a:/home/user");
    let r = hit(&app, "t1").inner_rect;
    app.on_mouse(ev(L_DOWN, r.x, r.y, Mods::SHIFT));
    app.on_mouse(ev(L_UP, r.x, r.y, Mods::SHIFT));
    assert!(app.selection.is_none());
    assert!(host_out.lock().unwrap().is_empty());
    assert_eq!(backlog(&app), 0);

    app.on_mouse(ev(L_DOWN, r.x, r.y, Mods::SHIFT));
    app.on_mouse(ev(L_DRAG, r.x + 5, r.y, Mods::NONE));
    app.on_mouse(ev(L_UP, r.x + 5, r.y, Mods::NONE));
    assert_eq!(backlog(&app), 0);
    assert!(!host_out.lock().unwrap().is_empty());
}

#[tokio::test]
async fn any_event_moved_blocked_while_selecting_resumes_after_done() {
    let (mut app, _) = routing_app(&["t1", "t2"], b"\x1b[?1003;1006h", "alice@host-a");
    app.shell.copy_on_select = false;
    let (r1, r2) = (hit(&app, "t1").inner_rect, hit(&app, "t2").inner_rect);
    app.on_mouse(ev(MouseEventKind::Moved, r1.x + 1, r1.y, Mods::NONE));
    assert_eq!(app.pane.input_backlog().0, 1);

    app.on_mouse(ev(L_DOWN, r1.x, r1.y, Mods::SHIFT));
    app.on_mouse(ev(MouseEventKind::Moved, r1.x + 2, r1.y, Mods::NONE));
    app.on_mouse(ev(MouseEventKind::Moved, r2.x + 1, r2.y, Mods::NONE));
    assert_eq!(app.pane.input_backlog().0, 1);

    app.on_mouse(ev(L_DRAG, r1.x + 4, r1.y, Mods::NONE));
    app.on_mouse(ev(MouseEventKind::Moved, r1.x + 5, r1.y, Mods::NONE));
    assert_eq!(app.pane.input_backlog().0, 1);

    app.on_mouse(ev(L_UP, r1.x + 4, r1.y, Mods::NONE));
    assert!(app.selection.as_ref().is_some_and(|s| s.is_visible()));
    app.on_mouse(ev(MouseEventKind::Moved, r1.x + 2, r1.y, Mods::NONE));
    assert_eq!(app.pane.input_backlog().0, 2);
}

#[tokio::test]
async fn cell_1006_and_pixel_1016_shift_bypass_send_zero_packets() {
    let (mut app, _) = routing_app(&["t1"], b"\x1b[?1002;1006h", "alice@host-a");
    let r = hit(&app, "t1").inner_rect;
    for (k, c, m) in [
        (L_DOWN, r.x, Mods::SHIFT),
        (L_DRAG, r.x + 4, Mods::SHIFT),
        (L_UP, r.x + 4, Mods::NONE),
    ] {
        app.on_host_mouse(ev(k, c, r.y, m));
    }
    assert_eq!(app.pane.input_backlog().0, 0);

    let geom = crate::mouse_geometry::HostGeometry::current()
        .unwrap_or_else(|| crate::mouse_geometry::HostGeometry::new(80, 24, 800, 480).unwrap());
    draw_app(&mut app, geom.cols, geom.rows);
    app.host_sgr_pixel_mouse = Some(true);
    app.host_facts.cell_px = Some((
        (geom.width_px / u32::from(geom.cols)).max(1),
        (geom.height_px / u32::from(geom.rows)).max(1),
    ));
    app.pane
        .install_vt(mouse_vt(b"\x1b[?1002;1016h", "alice@host-a"));
    app.sync_pixel_mouse();
    assert!(app.host_pixel_mouse_active);

    let r = hit(&app, "t1").inner_rect;
    let px_at = |col: u16, row: u16| -> (u32, u32) {
        let cw = geom.width_px / u32::from(geom.cols);
        let ch = geom.height_px / u32::from(geom.rows);
        (
            u32::from(col) * cw + cw / 2 + 1,
            u32::from(row) * ch + ch / 2 + 1,
        )
    };
    for (k, c, m) in [
        (L_DOWN, r.x, Mods::SHIFT),
        (L_DRAG, r.x + 4, Mods::SHIFT),
        (L_UP, r.x + 4, Mods::NONE),
    ] {
        let mut m_ev = ev(k, c, r.y, m);
        m_ev.sgr_position = Some(px_at(c, r.y));
        app.on_host_mouse(m_ev);
    }
    assert_eq!(app.pane.input_backlog().0, 0);

    for (k, c) in [(L_DOWN, r.x), (L_DRAG, r.x + 4), (L_UP, r.x + 4)] {
        let mut m_ev = ev(k, c, r.y, Mods::NONE);
        m_ev.sgr_position = Some(px_at(c, r.y));
        app.on_host_mouse(m_ev);
    }
    assert_eq!(app.pane.input_backlog().0, 3);
}

#[tokio::test]
async fn pending_plain_press_suppresses_hover_until_release() {
    let (mut app, _) = routing_app_with(
        &["t1"],
        &|| mouse_vt(b"\x1b[?1003;1006h", "hello"),
        |shell| shell.select_reporting_panes = true,
    );
    let r = hit(&app, "t1").inner_rect;
    let hover = ev(MouseEventKind::Moved, r.x + 2, r.y, Mods::NONE);
    app.on_mouse(ev(L_DOWN, r.x, r.y, Mods::NONE));
    app.on_mouse(hover);
    assert_eq!(backlog(&app), 0);
    app.on_mouse(ev(L_UP, r.x, r.y, Mods::NONE));
    assert_eq!(backlog(&app), 2);
    app.on_mouse(hover);
    assert_eq!(backlog(&app), 3);
}

#[tokio::test]
async fn shift_wheel_scrolls_primary_screen_when_mouse_reporting_is_on() {
    let mut lines = String::new();
    for i in 1..=30 {
        lines.push_str(&format!("line-{i:02}\r\n"));
    }
    let (mut app, _) = routing_app(&["t1"], b"\x1b[?1002;1003;1006h", &lines);
    let r = hit(&app, "t1").inner_rect;
    let scrolled_back = |app: &App| {
        let bar = app.pane.vt_ref().and_then(|vt| vt.scrollbar()).unwrap();
        bar.total - bar.offset - bar.len
    };
    assert_eq!(scrolled_back(&app), 0);

    // Unmodified wheel still forwards to the reporting child.
    app.on_mouse(ev(MouseEventKind::ScrollUp, r.x + 1, r.y + 1, Mods::NONE));
    assert_eq!(backlog(&app), 1);
    assert_eq!(scrolled_back(&app), 0);

    // Shift+wheel scrolls local scrollback on the primary screen without
    // forwarding wheel packets to the child.
    app.on_mouse(ev(MouseEventKind::ScrollUp, r.x + 1, r.y + 1, Mods::SHIFT));
    assert_eq!(backlog(&app), 1);
    assert!(scrolled_back(&app) > 0);
    let after_up = scrolled_back(&app);

    app.on_mouse(ev(
        MouseEventKind::ScrollDown,
        r.x + 1,
        r.y + 1,
        Mods::SHIFT,
    ));
    assert_eq!(backlog(&app), 1);
    assert!(scrolled_back(&app) < after_up);

    // On the alternate screen there is no scrollback: Shift+wheel forwards.
    app.pane.vt().unwrap().feed(b"\x1b[?1049h\x1b[?1002;1006h");
    app.on_mouse(ev(MouseEventKind::ScrollUp, r.x + 1, r.y + 1, Mods::SHIFT));
    assert_eq!(backlog(&app), 2);
}
