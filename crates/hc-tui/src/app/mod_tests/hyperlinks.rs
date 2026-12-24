//! End-to-end OSC 8 hyperlink passthrough and `Ctrl+Click` URL opening tests.

use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hc_vt::Mods;
use ratatui::Terminal;
use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Rect, Size};

use super::*;
use crate::ansi::{AnsiBackend, FrameCursor, HostCursor};
use crate::app::input::{MouseButton, MouseEventKind, MouseInput};

struct FixedAnsi {
    inner: AnsiBackend<Vec<u8>>,
    size: Size,
}

impl FixedAnsi {
    fn new(width: u16, height: u16) -> Self {
        Self {
            inner: AnsiBackend::new(Vec::new()),
            size: Size::new(width, height),
        }
    }

    fn take_bytes(&mut self) -> Vec<u8> {
        std::mem::take(self.inner.out_mut())
    }
}

impl FrameCursor for FixedAnsi {
    fn set_frame_cursor(&mut self, cursor: HostCursor) {
        self.inner.set_frame_cursor(cursor);
    }
    fn clear_owed(&self) -> bool {
        self.inner.clear_owed()
    }
    fn set_frame_hyperlinks(
        &mut self,
        links: crate::hyperlinks::ScreenHyperlinks,
        repaints: Vec<(u16, u16, Cell)>,
    ) {
        self.inner.set_frame_hyperlinks(links, repaints);
    }
    fn emitted(&self) -> bool {
        self.inner.emitted()
    }
}

impl Backend for FixedAnsi {
    type Error = io::Error;
    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.inner.draw(content)
    }
    fn hide_cursor(&mut self) -> io::Result<()> {
        self.inner.hide_cursor()
    }
    fn show_cursor(&mut self) -> io::Result<()> {
        self.inner.show_cursor()
    }
    fn get_cursor_position(&mut self) -> io::Result<Position> {
        Ok(Position::new(0, 0))
    }
    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        self.inner.set_cursor_position(position)
    }
    fn clear(&mut self) -> io::Result<()> {
        self.inner.clear()
    }
    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        self.inner.clear_region(clear_type)
    }
    fn size(&self) -> io::Result<Size> {
        Ok(self.size)
    }
    fn window_size(&mut self) -> io::Result<WindowSize> {
        Ok(WindowSize {
            columns_rows: self.size,
            pixels: Size::new(self.size.width * 10, self.size.height * 20),
        })
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn app_with_vt(vt: hc_vt::Vt) -> (App, Arc<Mutex<Vec<String>>>) {
    let opened = Arc::new(Mutex::new(Vec::new()));
    let mut app = app_with(&["t1"]);
    app.shell.sidebar_start_collapsed = true;
    app.shell_state.sidebar_collapsed = true;
    app.focused = Some("t1".into());
    app.refresh_projection();
    app.sync_target();
    app.pane.install_vt(vt);
    let opened_hook = Arc::clone(&opened);
    app.open_url = Arc::new(move |url| {
        opened_hook.lock().unwrap().push(url.to_owned());
        Ok(())
    });
    (app, opened)
}

fn ctrl_click(app: &mut App, col: u16, row: u16) {
    app.on_mouse(MouseInput {
        kind: MouseEventKind::Down(MouseButton::Left),
        col,
        row,
        mods: Mods::CTRL,
        sgr_position: None,
    });
}

#[tokio::test]
async fn osc8_hyperlink_passes_through_ansi_backend_and_clears_under_modal() {
    let mut vt = hc_vt::Vt::new(60, 10, 1024);
    vt.feed(
        b"go \x1b]8;;https://preview.example/album\x1b\\\xe7\x82\xb9\xe5\x87\xbb\x1b]8;;\x1b\\ ok",
    );
    let (mut app, _opened) = app_with_vt(vt);

    let mut host_vt = hc_vt::Vt::new(80, 24, 0);
    let mut term = Terminal::new(FixedAnsi::new(80, 24)).unwrap();
    let t0 = Instant::now();
    app.sched.mark_dirty(t0);
    app.maybe_draw(&mut term, t0).unwrap();
    host_vt.feed(&term.backend_mut().take_bytes());

    let rect = app.hit_map.panes[0].inner_rect;
    // "go " = 3 cells, "点击" = cols 3..7 inside the pane.
    for dx in 3..7u16 {
        assert_eq!(
            host_vt
                .hyperlink_at_viewport(rect.x + dx, rect.y)
                .as_deref(),
            Some("https://preview.example/album"),
            "host col {}",
            rect.x + dx
        );
    }
    assert_eq!(host_vt.hyperlink_at_viewport(rect.x + 2, rect.y), None);

    // Opening the help modal suppresses pane hyperlinks underneath it.
    app.help = true;
    let t1 = t0 + Duration::from_secs(1);
    app.sched.mark_dirty(t1);
    app.maybe_draw(&mut term, t1).unwrap();
    host_vt.feed(&term.backend_mut().take_bytes());
    assert_eq!(host_vt.hyperlink_at_viewport(rect.x + 3, rect.y), None);

    // Closing the modal restores the OSC 8 hyperlink on the host screen.
    app.help = false;
    let t2 = t1 + Duration::from_secs(1);
    app.sched.mark_dirty(t2);
    app.maybe_draw(&mut term, t2).unwrap();
    host_vt.feed(&term.backend_mut().take_bytes());
    assert_eq!(
        host_vt.hyperlink_at_viewport(rect.x + 3, rect.y).as_deref(),
        Some("https://preview.example/album")
    );
}

#[tokio::test]
async fn ctrl_click_opens_osc8_link_including_wide_cjk_trailing_cell() {
    let mut vt = hc_vt::Vt::new(60, 10, 1024);
    vt.feed(
        b"go \x1b]8;;https://preview.example/album\x1b\\\xe7\x82\xb9\xe5\x87\xbb\x1b]8;;\x1b\\ ok",
    );
    let (mut app, opened) = app_with_vt(vt);
    draw_to(&mut app, 80, 24);
    let rect = app.hit_map.panes[0].inner_rect;

    // Click on the trailing half of the first wide CJK glyph ('点' occupies cols 3..5).
    ctrl_click(&mut app, rect.x + 4, rect.y);
    assert_eq!(
        opened.lock().unwrap().as_slice(),
        ["https://preview.example/album"]
    );
    assert!(
        app.selection.is_none(),
        "activating a link must not start local selection"
    );
}

#[tokio::test]
async fn ctrl_click_opens_plain_text_wrapped_url_and_rejects_unsafe_scheme() {
    let mut vt = hc_vt::Vt::new(20, 6, 1024);
    vt.feed(b"see https://example.com/wrapped/path/123 ok\r\n");
    vt.feed(b"\x1b]8;;file:///etc/passwd\x1b\\secret\x1b]8;;\x1b\\");
    let (mut app, opened) = app_with_vt(vt);
    draw_to(&mut app, 24, 10);
    let rect = app.hit_map.panes[0].inner_rect;

    // Row 0..1 holds the wrapped URL; click inside row 1 on the continuation.
    ctrl_click(&mut app, rect.x + 4, rect.y + 1);
    assert_eq!(
        opened.lock().unwrap().as_slice(),
        ["https://example.com/wrapped/path/123"]
    );

    // `file://` OSC 8 links never invoke `open_url` (`xdg-open`/`open`): they
    // route to the built-in read-only file preview modal instead.
    opened.lock().unwrap().clear();
    ctrl_click(&mut app, rect.x + 1, rect.y + 3);
    assert!(opened.lock().unwrap().is_empty());
    assert!(
        app.file_preview.is_some(),
        "local file:// OSC 8 link should open the read-only preview modal"
    );
}

#[tokio::test]
async fn open_url_failure_surfaces_a_notice() {
    let mut vt = hc_vt::Vt::new(60, 10, 1024);
    vt.feed(b"\x1b]8;;https://fail.example\x1b\\broken\x1b]8;;\x1b\\");
    let (mut app, _) = app_with_vt(vt);
    app.open_url = Arc::new(|_| Err("xdg-open: not found".into()));
    draw_to(&mut app, 80, 24);
    let rect: Rect = app.hit_map.panes[0].inner_rect;

    ctrl_click(&mut app, rect.x + 1, rect.y);
    let notice = app.notice.as_ref().expect("error notice shown");
    assert_eq!(notice.title, "Open link failed");
    assert!(
        notice.body.contains("xdg-open: not found"),
        "{}",
        notice.body
    );
}
