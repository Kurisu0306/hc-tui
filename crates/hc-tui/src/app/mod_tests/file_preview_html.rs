//! End-to-end and shell-script tests for HTML Quick Preview:
//! - Built-in Gallery (Kitty graphics + half-block), Reader (wrap + search),
//!   and Source views for embedded base64 and local relative images.
//! - Zero-config `o` host browser launch (direct local + private `0600` temp
//!   file with RAII cleanup for remote HTML).

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hc_proto::watch::Link;
use hc_vt::{Action as KeyAction, Key, KeyInput, Mods};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::branch_probe_support::{rpc_error, serve};
use super::*;
use crate::app::file_preview::FilePreviewStatus;
use crate::app::file_preview_html::HtmlViewMode;
use crate::app::file_preview_html_load::EXEC_HTML_CHUNK_SCRIPT;
use crate::app::input::{MouseButton, MouseEventKind, MouseInput, TerminalKey};
use crate::testcore;

const HTML_METHODS: &[&str] = &[
    "machine.exec",
    "terminal.run",
    "terminal.get",
    "terminal.label",
    "terminal.keep",
    "doc.get",
    "doc.set",
    "machine.list",
    "terminal.list",
];

struct HtmlHarness {
    app: App,
    opened_urls: Arc<Mutex<Vec<String>>>,
    opened_ext: Arc<Mutex<Vec<Vec<String>>>>,
}

fn html_app_for_pane(pane_id: &str, cwd: &str, vt: hc_vt::Vt) -> HtmlHarness {
    let opened_urls = Arc::new(Mutex::new(Vec::new()));
    let opened_ext = Arc::new(Mutex::new(Vec::new()));

    let mut app = app();
    let mut term = crate::sidebar::fixture::term(pane_id);
    term.pid = Some(1);
    term.created_ms = 1;
    term.cwd = cwd.to_owned();
    term.labels.insert("herdr.space".into(), "demo".into());
    term.labels.insert("herdr.tab".into(), "main".into());
    let mut view = View {
        link: Link::Online,
        rpc: Link::Online,
        core: Some(hc_proto::hello::CoreInfo {
            id: "core-fake-1".into(),
            name: "fake-core".into(),
            hostname: None,
        }),
        machines: Some(
            crate::project::machine_of(pane_id)
                .map(|m| vec![crate::sidebar::fixture::machine(m, "online")])
                .unwrap_or_default(),
        ),
        ..Default::default()
    };
    view.inventory_mut().replace(1, vec![term]);
    app.view = view;
    app.shell.sidebar_start_collapsed = true;
    app.shell_state.sidebar_collapsed = true;
    app.focused = Some(pane_id.to_owned());
    app.refresh_projection();
    app.sync_target();
    app.pane.install_vt(vt);

    let url_hook = Arc::clone(&opened_urls);
    app.open_url = Arc::new(move |url: &str| {
        url_hook.lock().unwrap().push(url.to_owned());
        Ok(())
    });
    let ext_hook = Arc::clone(&opened_ext);
    app.open_external = Arc::new(move |argv: &[String]| {
        ext_hook.lock().unwrap().push(argv.to_vec());
        Ok(())
    });
    HtmlHarness {
        app,
        opened_urls,
        opened_ext,
    }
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

fn press_char(app: &mut App, ch: char) {
    app.on_key(
        TerminalKey::new(KeyInput {
            key: Key::Char(ch),
            mods: Mods::NONE,
            action: KeyAction::Press,
        }),
        100,
    );
}

fn press_key(app: &mut App, key: Key) {
    app.on_key(
        TerminalKey::new(KeyInput {
            key,
            mods: Mods::NONE,
            action: KeyAction::Press,
        }),
        100,
    );
}

async fn recv_html_response(app: &mut App) {
    let resp = tokio::time::timeout(Duration::from_secs(5), app.file_preview_rx.recv())
        .await
        .expect("timed out waiting for html preview response")
        .expect("file preview channel closed");
    app.on_file_preview_response(resp);
}

fn buffer_text(backend: &TestBackend) -> String {
    let buf = backend.buffer();
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn encode_solid_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(width, height, image::Rgba(rgba));
    let mut out = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut out);
    image::ImageEncoder::write_image(
        encoder,
        img.as_raw(),
        width,
        height,
        image::ExtendedColorType::Rgba8,
    )
    .expect("encode png");
    out
}

fn expected_host_browser() -> &'static str {
    if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    }
}

#[tokio::test]
async fn ctrl_click_local_html_gallery_reader_source_kitty_graphics_and_browser_open() {
    let dir = crate::test_support::TestDir::new("hctui-preview-html");
    let png_a = encode_solid_png(48, 24, [220, 40, 40, 255]);
    let png_b = encode_solid_png(32, 32, [40, 180, 90, 255]);
    let png_rel = encode_solid_png(40, 20, [40, 90, 220, 255]);
    let b64_a = crate::selection::base64_encode(&png_a);
    let b64_b = crate::selection::base64_encode(&png_b);
    std::fs::write(dir.join("relative.png"), &png_rel).unwrap();

    let html = format!(
        r#"<!doctype html>
<html>
<head>
  <title>Visual Diff &amp; Review</title>
  <style>body {{ color: #fff; }}</style>
  <script>console.log("hidden_script_token");</script>
</head>
<body>
  <section>
    <h2>Desktop Layout</h2>
    <p>Compare before and after headers.</p>
    <figure>
      <figcaption>Before capture</figcaption>
      <img src="data:image/png;base64,{b64_a}" alt="ignored_alt">
    </figure>
    <figure>
      <img src="data:image/png;base64,{b64_b}" alt="After fallback">
      <figcaption>After capture</figcaption>
    </figure>
  </section>
  <section hidden>
    <h2>Mobile Layout</h2>
    <p>Compact drawer verification.</p>
    <figure>
      <img src="relative.png" alt="Mobile relative shot">
    </figure>
    <table>
      <tr><th>Suite</th><th>Result</th></tr>
      <tr><td>Regression</td><td>UNIQUE_TABLE_NEEDLE</td></tr>
    </table>
  </section>
</body>
</html>"#
    );
    let report = dir.join("review-report.html");
    std::fs::write(&report, &html).unwrap();

    let mut vt = hc_vt::Vt::new(120, 10, 1024);
    let line = format!("see diff (sandbox:{}) ok", report.display());
    vt.feed(line.as_bytes());
    let HtmlHarness {
        mut app,
        opened_urls,
        opened_ext,
    } = html_app_for_pane("t1", dir.path().to_str().unwrap(), vt);
    app.shell.kitty_graphics = true;
    app.host_kitty_graphics = Some(true);
    app.host_facts.cell_px = Some((10, 20));

    draw_to(&mut app, 110, 32);
    let rect = app.hit_map.panes[0].inner_rect;
    let link_col = u16::try_from(line.find("sandbox:").unwrap() + 10).unwrap();
    ctrl_click(&mut app, rect.x + link_col, rect.y);
    recv_html_response(&mut app).await;

    // Starts in Gallery mode at slide 1/3 with caption above Kitty graphics area.
    let screen1 = buffer_text(&draw_to(&mut app, 110, 32));
    assert!(
        screen1.contains("Visual Diff & Review")
            && screen1.contains("Desktop Layout")
            && screen1.contains("Before capture")
            && screen1.contains("1/3"),
        "gallery screen missing title/heading/caption/counter:\n{screen1}"
    );
    assert!(
        screen1.contains("o browser") && screen1.contains("t reader"),
        "gallery footer missing expected hints:\n{screen1}"
    );
    assert!(
        app.file_preview_hits.image_area.y > app.file_preview_hits.body.y,
        "gallery Kitty graphics area must sit below the caption strip"
    );
    assert_eq!(app.graphics_frame.len(), 1);
    let first_id = app.graphics_frame[0].image.id;
    let first_gen = app.graphics_frame[0].image.generation;
    let cmds1 = String::from_utf8_lossy(&app.frame_graphics(false)).into_owned();
    assert!(cmds1.contains("\x1b_Ga=t") && cmds1.contains("\x1b_Ga=p"));

    // Right arrow advances to slide 2/3 (`<figcaption>` after `<img>`) with a new image id.
    press_key(&mut app, Key::ArrowRight);
    let screen2 = buffer_text(&draw_to(&mut app, 110, 32));
    assert!(
        screen2.contains("After capture") && screen2.contains("2/3"),
        "second slide missing post-img figcaption or counter:\n{screen2}"
    );
    assert_eq!(app.graphics_frame.len(), 1);
    assert_ne!(app.graphics_frame[0].image.id, first_id);
    assert_ne!(app.graphics_frame[0].image.generation, first_gen);
    let cmds2 = String::from_utf8_lossy(&app.frame_graphics(false)).into_owned();
    assert!(cmds2.contains("\x1b_Ga=t") && cmds2.contains("\x1b_Ga=p"));

    // End jumps to slide 3/3 (loaded from relative local PNG inside `<section hidden>`).
    press_key(&mut app, Key::End);
    let screen3 = buffer_text(&draw_to(&mut app, 110, 32));
    assert!(
        screen3.contains("Mobile Layout")
            && screen3.contains("Mobile relative shot")
            && screen3.contains("3/3"),
        "third slide should resolve relative image from hidden section:\n{screen3}"
    );

    // `t` switches to Reader mode: Kitty placement is deleted and extracted text is searchable.
    press_char(&mut app, 't');
    let reader_screen = buffer_text(&draw_to(&mut app, 110, 32));
    assert!(
        reader_screen.contains("## Desktop Layout")
            && reader_screen.contains("Regression │ UNIQUE_TABLE_NEEDLE")
            && !reader_screen.contains("hidden_script_token"),
        "reader view missing extracted headings/table or leaked script:\n{reader_screen}"
    );
    assert!(app.graphics_frame.is_empty());
    let clear_cmds = String::from_utf8_lossy(&app.frame_graphics(false)).into_owned();
    assert!(clear_cmds.contains("\x1b_Ga=d"), "{clear_cmds:?}");

    // Search inside Reader mode finds the table needle.
    press_char(&mut app, '/');
    for ch in "UNIQUE_TABLE_NEEDLE".chars() {
        press_char(&mut app, ch);
    }
    press_key(&mut app, Key::Enter);
    assert_eq!(app.file_preview.as_ref().unwrap().matches.len(), 1);

    // `s` switches to Source mode showing raw HTML, `t` goes back to Reader, `s` -> Source -> Gallery.
    press_char(&mut app, 's');
    let source_screen = buffer_text(&draw_to(&mut app, 110, 32));
    assert!(
        source_screen.contains("<!doctype html>"),
        "source mode should show raw html:\n{source_screen}"
    );
    press_char(&mut app, 't');
    assert!(matches!(
        &app.file_preview.as_ref().unwrap().status,
        FilePreviewStatus::Html(h) if h.mode == HtmlViewMode::Reader
    ));
    press_char(&mut app, 's');
    press_char(&mut app, 's');
    assert!(matches!(
        &app.file_preview.as_ref().unwrap().status,
        FilePreviewStatus::Html(h) if h.mode == HtmlViewMode::Gallery
    ));

    // `o` with zero config opens the local HTML directly in the host system browser.
    press_char(&mut app, 'o');
    assert!(opened_urls.lock().unwrap().is_empty());
    assert_eq!(
        opened_ext.lock().unwrap().as_slice(),
        [vec![
            expected_host_browser().to_owned(),
            report.to_str().unwrap().to_owned(),
        ]]
    );
}

#[tokio::test]
async fn ctrl_click_remote_html_chunks_and_cleans_up_private_temp_file() {
    let png_b64 = crate::selection::base64_encode(&encode_solid_png(24, 16, [80, 120, 240, 255]));
    let html_body = format!(
        "<!doctype html><title>Remote Audit</title><figure><figcaption>Remote shot</figcaption><img src=\"data:image/png;base64,{png_b64}\"></figure>"
    );

    let mut vt = hc_vt::Vt::new(90, 10, 1024);
    vt.feed(b"open /mnt/data/audit.html now");
    let HtmlHarness {
        mut app,
        opened_ext,
        ..
    } = html_app_for_pane("host-a/t1", "/srv/work", vt);

    let (rpc_tx, rpc_rx) = mpsc::channel(4);
    let (req_tx, _req_rx) = mpsc::channel(16);
    let body = html_body.clone();
    let _server = serve(
        rpc_rx,
        req_tx,
        HTML_METHODS,
        Arc::new(move |req: &Value| match req["method"].as_str() {
            Some("machine.exec") => {
                let mut payload =
                    format!("OK\t{}\t/mnt/data/audit.html\n", body.len()).into_bytes();
                payload.extend_from_slice(body.as_bytes());
                Ok(json!({
                    "code": 0, "signal": null,
                    "stdout": crate::selection::base64_encode(&payload),
                    "stderr": "",
                    "truncated": false, "timed_out": false, "ms": 2,
                }))
            }
            _ => rpc_error(-32601, "unknown_method"),
        }),
    );
    app.set_operations(testcore::shared_rpc_opener(rpc_tx));

    draw_to(&mut app, 110, 30);
    let rect = app.hit_map.panes[0].inner_rect;
    ctrl_click(&mut app, rect.x + 8, rect.y);
    recv_html_response(&mut app).await;

    let screen = buffer_text(&draw_to(&mut app, 110, 30));
    assert!(
        screen.contains("Remote Audit") && screen.contains("Remote shot"),
        "{screen}"
    );
    assert!(screen.contains("o browser"), "{screen}");

    // Pressing `o` materializes remote HTML into a private 0600 local temp file and launches browser.
    press_char(&mut app, 'o');
    let temp_path = {
        let calls = opened_ext.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0][0], expected_host_browser());
        PathBuf::from(&calls[0][1])
    };
    assert!(
        temp_path.exists(),
        "temp html file must exist while App lives"
    );
    assert_eq!(std::fs::read_to_string(&temp_path).unwrap(), html_body);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&temp_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "remote html temp file must be private 0600");
    }
    drop(app);
    assert!(
        !temp_path.exists(),
        "dropping App must delete temporary remote HTML files"
    );
}

#[tokio::test]
async fn ctrl_click_text_only_html_opens_in_reader_mode() {
    let dir = crate::test_support::TestDir::new("hctui-preview-html-text");
    let report = dir.join("summary.htm");
    std::fs::write(
        &report,
        "<!doctype html><html><head><title>Plain Summary</title></head><body><h1>Headline</h1><p>Just text content.</p></body></html>",
    )
    .unwrap();

    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"read summary.htm please");
    let HtmlHarness {
        mut app,
        opened_ext,
        ..
    } = html_app_for_pane("t1", dir.path().to_str().unwrap(), vt);
    draw_to(&mut app, 100, 28);
    let rect = app.hit_map.panes[0].inner_rect;
    ctrl_click(&mut app, rect.x + 8, rect.y);
    recv_html_response(&mut app).await;

    let screen = buffer_text(&draw_to(&mut app, 100, 28));
    assert!(
        screen.contains("# Headline") && screen.contains("Just text content."),
        "text-only HTML should open directly in Reader mode:\n{screen}"
    );
    assert!(
        !screen.contains("t gallery")
            && (screen.contains("s source") || screen.contains("s src"))
            && screen.contains("o browser"),
        "text-only HTML footer should omit gallery toggle:\n{screen}"
    );

    // `s` toggles Source -> Reader; `o` launches browser.
    press_char(&mut app, 's');
    assert!(matches!(
        &app.file_preview.as_ref().unwrap().status,
        FilePreviewStatus::Html(h) if h.mode == HtmlViewMode::Source
    ));
    press_char(&mut app, 's');
    assert!(matches!(
        &app.file_preview.as_ref().unwrap().status,
        FilePreviewStatus::Html(h) if h.mode == HtmlViewMode::Reader
    ));
    press_char(&mut app, 'o');
    assert_eq!(opened_ext.lock().unwrap().len(), 1);
}

#[test]
fn remote_html_chunk_script_expands_tilde_without_doubling_home() {
    let home = crate::test_support::TestDir::new("hctui-html-sh-home");
    let cwd = crate::test_support::TestDir::new("hctui-html-sh-cwd");

    let reports = home.join(".reports");
    std::fs::create_dir_all(&reports).unwrap();
    let html_file = reports.join("diff [1].html");
    let body = b"<h1>ok</h1>";
    std::fs::write(&html_file, body).unwrap();

    let home_str = home.path().to_str().unwrap();
    let cwd_str = cwd.path().to_str().unwrap();

    let out = Command::new("sh")
        .args([
            "-c",
            EXEC_HTML_CHUNK_SCRIPT,
            "sh",
            "~/.reports/diff [1].html",
            cwd_str,
            "16777216",
            "0",
            "96",
        ])
        .env("HOME", format!("{home_str}/"))
        .output()
        .expect("run EXEC_HTML_CHUNK_SCRIPT");
    assert!(out.status.success(), "{out:?}");
    let mut expected = format!("OK\t{}\t{}\n", body.len(), html_file.display()).into_bytes();
    expected.extend_from_slice(body);
    assert_eq!(out.stdout, expected);
}
