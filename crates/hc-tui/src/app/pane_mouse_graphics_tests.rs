//! Images a pane's program draws reach the host terminal as kitty graphics
//! commands, follow the pane through scrolling, resizing and zooming, and
//! go away with it.

use std::time::Instant;

use ratatui::backend::{Backend, ClearType, TestBackend, WindowSize};
use ratatui::layout::{Position, Size};
use ratatui::{Terminal, buffer::Cell};

use super::shift_bypass::routing_app_with;
use super::*;

/// 2x2 RGBA pixels, base64 computed outside the code under test.
pub(super) const PIXELS_B64: &str = "/wAA/wD/AP8AAP///////w==";

/// A test backend that keeps the graphics commands of each frame and owes
/// the host a clear like the real backend does.
pub(super) struct Capture {
    inner: TestBackend,
    pending_clear: bool,
    graphics: Vec<u8>,
}

impl Capture {
    fn new(width: u16, height: u16) -> Self {
        Self {
            inner: TestBackend::new(width, height),
            pending_clear: true,
            graphics: Vec::new(),
        }
    }
}

impl Backend for Capture {
    type Error = <TestBackend as Backend>::Error;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.pending_clear = false;
        self.inner.draw(content)
    }
    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.hide_cursor()
    }
    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.show_cursor()
    }
    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        self.inner.get_cursor_position()
    }
    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> Result<(), Self::Error> {
        self.inner.set_cursor_position(position)
    }
    fn clear(&mut self) -> Result<(), Self::Error> {
        self.pending_clear = true;
        self.inner.clear()
    }
    fn clear_region(&mut self, clear_type: ClearType) -> Result<(), Self::Error> {
        if matches!(clear_type, ClearType::All) {
            self.pending_clear = true;
        }
        self.inner.clear_region(clear_type)
    }
    fn size(&self) -> Result<Size, Self::Error> {
        self.inner.size()
    }
    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        self.inner.window_size()
    }
    fn flush(&mut self) -> Result<(), Self::Error> {
        self.inner.flush()
    }
}

impl crate::ansi::FrameCursor for Capture {
    fn set_frame_graphics(&mut self, commands: Vec<u8>) {
        self.graphics = commands;
    }
    fn clear_owed(&self) -> bool {
        self.pending_clear
    }
}

pub(super) fn apc(control: &str, payload: &str) -> Vec<u8> {
    format!("\x1b_G{control};{payload}\x1b\\").into_bytes()
}

/// A VT whose program drew a 4x2 cell image in the top-left corner.
fn image_vt() -> hc_vt::Vt {
    let mut vt = hc_vt::Vt::new(60, 10, 1 << 16);
    vt.enable_kitty_graphics().unwrap();
    vt.set_cell_px(10, 20);
    vt.feed(&apc("a=T,f=32,s=2,v=2,i=7,c=4,r=2,q=2", PIXELS_B64));
    vt
}

fn app(ids: &[&str], graphics: bool) -> App {
    let (mut app, _) = routing_app_with(ids, &image_vt, |shell| shell.kitty_graphics = graphics);
    if graphics {
        app.host_kitty_graphics = Some(true);
    }
    app
}

/// Draws one frame and returns the graphics commands it carried.
pub(super) fn frame(app: &mut App, term: &mut Terminal<Capture>) -> String {
    // Each frame is a second after the last, so the scheduler never defers it.
    static SECONDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = Instant::now()
        + std::time::Duration::from_secs(
            SECONDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1,
        );
    app.sched.mark_dirty(now);
    app.maybe_draw(term, now).unwrap();
    String::from_utf8(std::mem::take(&mut term.backend_mut().graphics)).unwrap()
}

pub(super) fn term() -> Terminal<Capture> {
    Terminal::new(Capture::new(80, 24)).unwrap()
}

/// One-based `CUP` for a pane's top-left content cell.
fn cup(app: &App, id: &str) -> String {
    let rect = app
        .hit_map
        .panes
        .iter()
        .find(|p| p.pane_id == id)
        .unwrap()
        .inner_rect;
    format!("\x1b[{};{}H", rect.y + 1, rect.x + 1)
}

#[tokio::test]
async fn a_pane_image_is_uploaded_and_placed_at_the_pane_once() {
    let mut app = app(&["t1"], true);
    let mut term = term();
    let out = frame(&mut app, &mut term);

    let place = format!(
        "{}\x1b_Ga=p,i=10000,p=1,c=4,r=2,z=0,C=1,q=2;",
        cup(&app, "t1")
    );
    assert!(
        out.starts_with(&format!(
            "\x1b_Ga=t,t=d,f=32,s=2,v=2,i=10000,q=2,m=0;{PIXELS_B64}\x1b\\"
        )),
        "{out:?}"
    );
    assert!(out.contains(&place), "{out:?}");
    // The picture did not change: nothing more to say.
    assert_eq!(frame(&mut app, &mut term), "");
}

#[tokio::test]
async fn a_remote_machines_pane_shows_its_image_like_a_local_one() {
    // The picture arrives in the pane's output stream, so where the
    // program runs does not matter; only the host terminal draws it.
    let mut app = app(&["host-a/t1"], true);
    let mut term = term();
    let out = frame(&mut app, &mut term);
    assert!(out.contains("a=t,t=d,f=32"), "{out:?}");
    assert!(out.contains("a=p,i=10000,"), "{out:?}");
}

#[tokio::test]
async fn images_wait_for_a_positive_host_graphics_probe() {
    let (mut app, _) = routing_app_with(&["t1"], &image_vt, |shell| shell.kitty_graphics = true);
    let mut term = term();
    // Before the probe reply arrives the host gets no image commands.
    assert_eq!(frame(&mut app, &mut term), "");
    app.on_host_reply(crate::host::HostReply::KittyGraphics(true));
    let out = frame(&mut app, &mut term);
    assert!(out.contains("a=t,t=d,f=32"), "{out:?}");
    assert!(out.contains("a=p,i=10000,"), "{out:?}");
}

#[tokio::test]
async fn nothing_is_drawn_unless_the_setting_is_on() {
    let mut app = app(&["t1"], false);
    let mut term = term();
    assert_eq!(frame(&mut app, &mut term), "");
}

#[tokio::test]
async fn scrolling_the_program_moves_the_placement_and_then_removes_it() {
    let mut app = app(&["t1"], true);
    let mut term = term();
    frame(&mut app, &mut term);

    // One line of output scrolls the image up: one of its two rows shows.
    app.displayed_pane_mut("t1")
        .unwrap()
        .vt()
        .unwrap()
        .feed(b"\x1b[10;1H\n");
    let out = frame(&mut app, &mut term);
    assert!(out.contains("a=p,i=10000,p=1,c=4,r=1,"), "{out:?}");
    assert!(!out.contains("a=t,"), "no second upload: {out:?}");

    // Two more lines and no row shows: placement is deleted, pixels stay
    // cached off-screen so scrolling back reuses the upload without `a=t`.
    app.displayed_pane_mut("t1")
        .unwrap()
        .vt()
        .unwrap()
        .feed(b"\n\n");
    let out = frame(&mut app, &mut term);
    assert_eq!(out, "\x1b_Ga=d,d=i,i=10000,p=1,q=2;\x1b\\");

    // Scrolling back up into scrollback brings the image back without re-uploading.
    app.displayed_pane_mut("t1")
        .unwrap()
        .vt()
        .unwrap()
        .scroll_delta(-3);
    let out = frame(&mut app, &mut term);
    assert!(
        !out.contains("a=t,"),
        "scrollback return must reuse upload: {out:?}"
    );
    assert!(out.contains("a=p,i=10000,"), "{out:?}");
}

#[tokio::test]
async fn a_host_clear_frees_the_old_images_and_sends_them_again() {
    let mut app = app(&["t1"], true);
    let mut term = term();
    frame(&mut app, &mut term);

    // A resize clears the host screen. Some hosts keep their stored images
    // through a clear, so the old upload is freed before the new one.
    term.backend_mut().inner.resize(100, 30);
    let out = frame(&mut app, &mut term);
    assert!(
        out.starts_with("\x1b_Ga=d,d=I,i=10000,q=2;\x1b\\\x1b_Ga=t,t=d,f=32,s=2,v=2,i=10001"),
        "{out:?}"
    );
    assert!(out.contains("a=p,i=10001,"), "{out:?}");
}

#[tokio::test]
async fn the_machine_placeholder_hides_a_retained_image() {
    let mut app = app(&["t1"], true);
    let mut term = term();
    frame(&mut app, &mut term);

    // The active machine goes away; its panes keep their VTs. The placement
    // leaves the screen while pixels remain in the bounded off-screen cache.
    app.projection.active_endpoint_id =
        crate::chrome::snapshot::ClientEndpointId::Remote("host-a".into());
    assert!(crate::app::notices::machine_placeholder_shows(&app));
    let out = frame(&mut app, &mut term);
    assert_eq!(out, "\x1b_Ga=d,d=i,i=10000,p=1,q=2;\x1b\\");

    // Disabling kitty_graphics frees cached off-screen images too.
    app.shell.kitty_graphics = false;
    let out = frame(&mut app, &mut term);
    assert_eq!(out, "\x1b_Ga=d,d=I,i=10000,q=2;\x1b\\");
}

#[tokio::test]
async fn zooming_a_pane_removes_the_hidden_panes_image_and_moves_its_own() {
    let mut app = app(&["t1", "t2"], true);
    let mut term = term();
    let out = frame(&mut app, &mut term);
    // Both panes show identical pixels in non-overlapping rects, so they share
    // one upload with two placements (`p=1` for t1, `p=2` for t2).
    assert_eq!(out.matches("a=t,").count(), 1, "{out:?}");
    assert!(out.contains("i=10000,q=2,m=0"), "{out:?}");
    assert!(out.contains("a=p,i=10000,p=1,"), "{out:?}");
    assert!(out.contains("a=p,i=10000,p=2,"), "{out:?}");

    let tab = app.projection.snapshot.focused_tab_id.clone().unwrap();
    app.projection.layouts.get_mut(&tab).unwrap().zoomed = Some("t2".into());
    app.sync_target();
    app.sync_observers();
    let out = frame(&mut app, &mut term);
    // t1 is covered: its placement is deleted. t2 fills the tab, moving its
    // placement to the new corner without a second upload.
    assert!(out.contains("a=d,d=i,i=10000,p=1,q=2;"), "{out:?}");
    assert!(!out.contains("d=I"), "{out:?}");
    assert!(out.contains("a=p,i=10000,p=2,"), "{out:?}");
    assert!(!out.contains("a=t,"), "{out:?}");
}
