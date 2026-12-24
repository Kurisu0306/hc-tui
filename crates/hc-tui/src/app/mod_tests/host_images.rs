//! The images this client uploaded to the host terminal are freed when
//! the host clears its screen and when the client leaves.

use super::*;

/// An app whose host terminal already holds one uploaded image, with the
/// bytes it writes to the host captured.
fn app_with_host_image() -> (App, std::sync::Arc<std::sync::Mutex<Vec<u8>>>) {
    let mut app = app();
    let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = sent.clone();
    app.host_control = Box::new(move |bytes| {
        sink.lock().unwrap().extend_from_slice(bytes);
        Ok(())
    });
    let mut vt = hc_vt::Vt::new(80, 24, 0);
    vt.enable_kitty_graphics().unwrap();
    vt.feed(b"\x1b_Ga=T,f=32,s=2,v=2,i=7,c=4,r=2,q=2;/wAA/wD/AP8AAP///////w==\x1b\\");
    let mut frame = Vec::new();
    crate::kitty_graphics::collect(
        &mut frame,
        "p1",
        ratatui::layout::Rect::new(0, 0, 80, 24),
        &vt,
    );
    app.graphics
        .encode(&frame, &mut |want| vt.kitty_image(want.image.id));
    (app, sent)
}

#[tokio::test]
async fn leaving_frees_the_images_the_host_still_holds() {
    let (mut app, sent) = app_with_host_image();
    app.release_host_images();
    let sent = String::from_utf8(sent.lock().unwrap().clone()).unwrap();
    assert_eq!(sent, "\x1b_Ga=d,d=I,i=10000,q=2;\x1b\\");
    // A second call has nothing left to free.
    app.release_host_images();
}

#[tokio::test]
async fn an_app_dropped_without_a_clean_exit_still_frees_the_images() {
    let (app, sent) = app_with_host_image();
    // An error out of `run`, or a panic, leaves the app to its destructor.
    drop(app);
    let sent = String::from_utf8(sent.lock().unwrap().clone()).unwrap();
    assert_eq!(sent, "\x1b_Ga=d,d=I,i=10000,q=2;\x1b\\");
}

#[tokio::test]
async fn a_cleared_host_screen_frees_old_images_before_drawing_new_ones() {
    let (mut app, _sent) = app_with_host_image();
    let commands = String::from_utf8(app.frame_graphics(true)).unwrap();
    assert_eq!(commands, "\x1b_Ga=d,d=I,i=10000,q=2;\x1b\\");
    assert!(app.frame_graphics(true).is_empty(), "freed only once");
}
