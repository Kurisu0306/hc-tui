//! Persistent-float mouse scrolling and selection: the float uses the
//! pane's scrollback/absolute-row machinery instead of visible cells.
use super::*;
use input::{MouseButton, MouseEventKind, MouseInput};
use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

fn pending(app: &mut App) {
    app.open_attach = Arc::new(|_| Box::pin(std::future::pending()));
    app.pane = pane::Pane::new(app.pane_tx.clone(), app.open_attach.clone());
}

fn mouse(kind: MouseEventKind, col: u16, row: u16) -> MouseInput {
    MouseInput {
        kind,
        col,
        row,
        mods: hc_vt::Mods::NONE,
        sgr_position: None,
    }
}

fn history_vt(lines: usize) -> hc_vt::Vt {
    let mut vt = hc_vt::Vt::new(60, 5, 4096);
    for line in 1..=lines {
        vt.feed(format!("line{line:02}").as_bytes());
        if line < lines {
            vt.feed(b"\r\n");
        }
    }
    vt
}

/// A shown persistent float whose attach never completes; its VT is
/// installed directly so input routing and drawing are real.
fn shown_float_app(vt: hc_vt::Vt) -> App {
    let mut app = app_with(&["t1"]);
    pending(&mut app);
    app.reconcile_published_view();
    let key = super::floats::spawn_shown(&mut app, "t9", 9);
    let mut terms: Vec<_> = app.view.inventory.terminals().values().cloned().collect();
    terms.push(super::floats::float_term("t9", &key.owner, 9));
    super::floats::publish(&mut app, terms);
    app.area = (80, 24);
    app.popup.as_mut().expect("float shown").pane.install_vt(vt);
    draw_to(&mut app, 80, 24);
    app
}

fn popup_hit(app: &App) -> crate::chrome::render::PaneHit {
    app.hit_map.popup.clone().expect("popup hit exists")
}

fn popup_bar(app: &App) -> (u64, u64, u64) {
    let bar = app
        .popup
        .as_ref()
        .and_then(|popup| popup.pane.vt_ref())
        .and_then(|vt| vt.scrollbar())
        .expect("popup scrollbar");
    (bar.total, bar.offset, bar.len)
}

fn capture_host(app: &mut App) -> Arc<Mutex<Vec<u8>>> {
    let out = Arc::new(Mutex::new(Vec::new()));
    let sink = out.clone();
    app.host_control = Box::new(move |bytes| {
        sink.lock().unwrap().extend_from_slice(bytes);
        Ok(())
    });
    out
}

fn press(app: &mut App, hit: &crate::chrome::render::PaneHit, col: u16, row: u16) {
    app.on_mouse(mouse(
        MouseEventKind::Down(MouseButton::Left),
        hit.inner_rect.x + col,
        hit.inner_rect.y + row,
    ));
}

fn drag(app: &mut App, col: u16, row: u16) {
    app.on_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), col, row));
}

fn release(app: &mut App, col: u16, row: u16) {
    app.on_mouse(mouse(MouseEventKind::Up(MouseButton::Left), col, row));
}

#[tokio::test]
async fn wheel_scrolls_a_non_reporting_float_and_output_stays_pinned() {
    let mut app = shown_float_app(history_vt(20));
    let hit = popup_hit(&app);
    let bottom_before = {
        let bar = popup_bar(&app);
        bar.0 - bar.2
    };
    assert_eq!(popup_bar(&app).1, bottom_before, "starts live");

    app.on_mouse(mouse(
        MouseEventKind::ScrollUp,
        hit.inner_rect.x + 1,
        hit.inner_rect.y + 1,
    ));
    let pinned = popup_bar(&app).1;
    assert!(pinned < bottom_before, "wheel up enters scrollback");

    app.popup
        .as_mut()
        .and_then(|popup| popup.pane.vt())
        .expect("popup vt")
        .feed(b"\r\nline21");
    assert_eq!(
        popup_bar(&app).1,
        pinned,
        "output does not yank the pinned viewport"
    );

    for _ in 0..3 {
        app.on_mouse(mouse(
            MouseEventKind::ScrollDown,
            hit.inner_rect.x + 1,
            hit.inner_rect.y + 1,
        ));
    }
    let bar = popup_bar(&app);
    assert_eq!(bar.1, bar.0 - bar.2, "wheel down reaches the live bottom");
}

#[tokio::test]
async fn wheel_reaches_a_mouse_reporting_float_program() {
    let mut vt = history_vt(20);
    vt.feed(b"\x1b[?1000h");
    assert!(vt.mouse_tracking());
    let mut app = shown_float_app(vt);
    let hit = popup_hit(&app);
    let before = popup_bar(&app).1;
    let backlog_before = app
        .popup
        .as_ref()
        .map(|popup| popup.pane.input_backlog().0)
        .unwrap_or_default();

    app.on_mouse(mouse(
        MouseEventKind::ScrollUp,
        hit.inner_rect.x + 1,
        hit.inner_rect.y + 1,
    ));

    let backlog = app
        .popup
        .as_ref()
        .map(|popup| popup.pane.input_backlog().0)
        .unwrap_or_default();
    assert_eq!(
        backlog,
        backlog_before + 1,
        "the wheel is encoded for the program"
    );
    assert_eq!(
        popup_bar(&app).1,
        before,
        "a reporting program's wheel does not scroll the host viewport"
    );

    // Shift+wheel bypasses primary-screen mouse reporting to scroll locally.
    let mut shift_up = mouse(
        MouseEventKind::ScrollUp,
        hit.inner_rect.x + 1,
        hit.inner_rect.y + 1,
    );
    shift_up.mods = hc_vt::Mods::SHIFT;
    app.on_mouse(shift_up);
    let backlog_after_shift = app
        .popup
        .as_ref()
        .map(|popup| popup.pane.input_backlog().0)
        .unwrap_or_default();
    assert_eq!(
        backlog_after_shift, backlog,
        "Shift+wheel must not forward to a primary-screen reporting float"
    );
    assert!(
        popup_bar(&app).1 < before,
        "Shift+wheel scrolls the float's local scrollback"
    );
}

#[tokio::test]
async fn dragging_above_the_float_top_autoscrolls_and_extends() {
    let mut vt = history_vt(20);
    vt.scroll_delta(-5);
    let mut app = shown_float_app(vt);
    let hit = popup_hit(&app);
    let before = popup_bar(&app).1;

    press(&mut app, &hit, 0, 2);
    drag(
        &mut app,
        hit.inner_rect.x,
        hit.inner_rect.y.saturating_sub(2),
    );
    assert!(
        app.selection_autoscroll.is_some(),
        "edge drag arms autoscroll"
    );

    let base = Instant::now() + Duration::from_secs(1);
    for tick in 0..8 {
        app.tick_selection(base + Duration::from_millis(31 * tick));
    }
    assert!(
        popup_bar(&app).1 < before,
        "autoscroll moved the float back through history"
    );
    let ((first_row, _), _) = app.selection.as_ref().expect("selection").ordered_cells();
    assert_eq!(first_row, 0, "the cursor extended into history");
}

#[tokio::test]
async fn dragging_below_the_float_bottom_scrolls_toward_live_output() {
    let mut vt = history_vt(20);
    vt.scroll_delta(-5);
    let mut app = shown_float_app(vt);
    let hit = popup_hit(&app);
    let below = hit.inner_rect.y + hit.inner_rect.height + 1;

    press(&mut app, &hit, 0, 2);
    drag(&mut app, hit.inner_rect.x, below);

    let bar = popup_bar(&app);
    assert_eq!(
        bar.1,
        bar.0 - bar.2,
        "two rows past the edge reaches the live bottom immediately"
    );
    assert!(app.selection_autoscroll.is_some());
}

#[tokio::test]
async fn output_during_a_float_selection_keeps_the_selected_text() {
    let mut app = shown_float_app(history_vt(5));
    let out = capture_host(&mut app);
    let hit = popup_hit(&app);

    press(&mut app, &hit, 0, 0);
    drag(&mut app, hit.inner_rect.x + 5, hit.inner_rect.y);
    let before = app.selection.as_ref().expect("selection").ordered_cells();
    app.popup
        .as_mut()
        .and_then(|popup| popup.pane.vt())
        .expect("popup vt")
        .feed(b"\r\nline06\r\nline07\r\nline08");
    let after = app.selection.as_ref().expect("selection").ordered_cells();
    assert_eq!(before, after, "absolute rows do not move");

    release(&mut app, hit.inner_rect.x + 5, hit.inner_rect.y);
    let expected = crate::selection::osc52_sequence(b"line01");
    assert_eq!(
        out.lock().unwrap().as_slice(),
        expected.as_bytes(),
        "copy reads the originally highlighted history row"
    );
}

#[tokio::test]
async fn float_selection_drag_builds_no_visible_popup_frame() {
    let mut app = shown_float_app(history_vt(8));
    let hit = popup_hit(&app);
    press(&mut app, &hit, 0, 0);
    let builds_before = app.probe.popup_frame_builds.load(Relaxed);
    let cells_before = app.probe.popup_frame_cells.load(Relaxed);

    for column in 1..8 {
        drag(&mut app, hit.inner_rect.x + column, hit.inner_rect.y);
        draw_to(&mut app, 80, 24);
    }

    assert_eq!(
        app.probe.popup_frame_builds.load(Relaxed),
        builds_before,
        "a drag must not rebuild the popup frame"
    );
    assert_eq!(
        app.probe.popup_frame_cells.load(Relaxed),
        cells_before,
        "a drag must not copy one String per visible cell"
    );
}

#[tokio::test]
async fn output_after_a_finished_float_selection_keeps_ctrl_c_copy_stable() {
    let mut app = shown_float_app(history_vt(5));
    app.shell.copy_on_select = false;
    let out = capture_host(&mut app);
    let hit = popup_hit(&app);

    press(&mut app, &hit, 0, 0);
    drag(&mut app, hit.inner_rect.x + 5, hit.inner_rect.y);
    release(&mut app, hit.inner_rect.x + 5, hit.inner_rect.y);
    assert!(
        out.lock().unwrap().is_empty(),
        "release copies nothing when copy_on_select is off"
    );

    app.popup
        .as_mut()
        .and_then(|popup| popup.pane.vt())
        .expect("popup vt")
        .feed(b"\r\nline06\r\nline07\r\nline08");
    assert!(
        app.selection.as_ref().is_some_and(|s| s.is_visible()),
        "the finished selection stays visible behind new output"
    );

    app.on_input(
        input::UiEvent::Key(term_key(
            hc_vt::Key::Char('c'),
            hc_vt::Mods::CTRL,
            hc_vt::Action::Press,
        )),
        80,
    );
    let expected = crate::selection::osc52_sequence(b"line01");
    assert_eq!(
        out.lock().unwrap().as_slice(),
        expected.as_bytes(),
        "Ctrl+C copies the retained history selection"
    );
    assert!(app.selection.is_none(), "Ctrl+C clears the selection");
}
