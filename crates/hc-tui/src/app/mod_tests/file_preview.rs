//! End-to-end tests for clickable file links, the Quick Preview modal,
//! cross-machine `file.read` / `machine.exec` fetching, `$EDITOR` popup,
//! OSC 52 copy, external opener safety, and zero-overhead `Ctrl+Hover`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use hc_proto::watch::Link;
use hc_vt::{Action as KeyAction, Key, KeyInput, Mods};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::branch_probe_support::{ran, rpc_error, serve};
use super::*;
use crate::app::input::{MouseButton, MouseEventKind, MouseInput, TerminalKey};
use crate::app::pane_mouse::MouseOutcome;
use crate::config::FileLinkAction;
use crate::testcore;

const PREVIEW_METHODS: &[&str] = &[
    "file.read",
    "machine.exec",
    "terminal.run",
    "doc.get",
    "machine.list",
    "terminal.list",
];

struct PreviewHarness {
    app: App,
    opened_urls: Arc<Mutex<Vec<String>>>,
    opened_ext: Arc<Mutex<Vec<Vec<String>>>>,
    host_bytes: Arc<Mutex<Vec<u8>>>,
}

fn app_for_pane(pane_id: &str, cwd: &str, vt: hc_vt::Vt) -> PreviewHarness {
    let opened_urls = Arc::new(Mutex::new(Vec::new()));
    let opened_ext = Arc::new(Mutex::new(Vec::new()));
    let host_bytes = Arc::new(Mutex::new(Vec::new()));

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
    let bytes_hook = Arc::clone(&host_bytes);
    app.set_host_control(Box::new(move |bytes| {
        bytes_hook.lock().unwrap().extend_from_slice(bytes);
        Ok(())
    }));
    PreviewHarness {
        app,
        opened_urls,
        opened_ext,
        host_bytes,
    }
}

fn ctrl_click(app: &mut App, col: u16, row: u16) -> MouseOutcome {
    app.on_mouse(MouseInput {
        kind: MouseEventKind::Down(MouseButton::Left),
        col,
        row,
        mods: Mods::CTRL,
        sgr_position: None,
    })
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

async fn recv_preview_response(app: &mut App) {
    let resp = tokio::time::timeout(Duration::from_secs(5), app.file_preview_rx.recv())
        .await
        .expect("timed out waiting for file preview response")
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

#[tokio::test]
async fn ctrl_click_file_link_previews_via_file_read_search_copy_and_close() {
    let mut vt = hc_vt::Vt::new(80, 12, 1024);
    vt.feed(
        b"check \x1b]8;;file:///home/alice/repo/src/store.py#L42-L44\x1b\\src/store.py:42-44\x1b]8;;\x1b\\ now",
    );
    let PreviewHarness {
        mut app,
        opened_urls,
        host_bytes,
        ..
    } = app_for_pane("host-a/t1", "/home/alice/repo", vt);

    let (rpc_tx, rpc_rx) = mpsc::channel(4);
    let (req_tx, mut req_rx) = mpsc::channel(16);
    let _server = serve(
        rpc_rx,
        req_tx,
        PREVIEW_METHODS,
        Arc::new(|req: &Value| match req["method"].as_str() {
            Some("machine.exec") => ran(0, false, "/home/alice\n", ""),
            Some("file.read") => {
                let text = (1..=60)
                    .map(|n| {
                        if n == 42 {
                            "def find_match(): # needle_here\n".to_owned()
                        } else if n == 50 {
                            "return needle_here\n".to_owned()
                        } else {
                            format!("line_content_{n}\n")
                        }
                    })
                    .collect::<String>();
                Ok(json!({
                    "text": text,
                    "first": 1,
                    "last": 60,
                    "lines": 60,
                }))
            }
            _ => rpc_error(-32601, "unknown_method"),
        }),
    );
    app.set_operations(testcore::shared_rpc_opener(rpc_tx));

    draw_to(&mut app, 100, 30);
    let rect = app.hit_map.panes[0].inner_rect;
    // Click on "src/store.py:42-44" (starts at col 6).
    ctrl_click(&mut app, rect.x + 8, rect.y);
    assert!(
        opened_urls.lock().unwrap().is_empty(),
        "file links must never be sent to open_url"
    );
    assert!(app.file_preview.is_some());

    recv_preview_response(&mut app).await;
    // Verify `file.read` targeted `host-a` with the decoded path.
    let mut saw_file_read = false;
    while let Ok(req) = req_rx.try_recv() {
        if req["method"] == "file.read" {
            assert_eq!(req["params"]["on"], "host-a");
            assert_eq!(req["params"]["path"], "/home/alice/repo/src/store.py");
            saw_file_read = true;
        }
    }
    assert!(saw_file_read, "expected file.read RPC call");

    let rendered = buffer_text(&draw_to(&mut app, 100, 30));
    assert!(
        rendered.contains("host-a") && rendered.contains("L42-44"),
        "header should show remote machine and line range:\n{rendered}"
    );
    assert!(
        rendered.contains("def find_match(): # needle_here"),
        "preview should auto-scroll to line 42:\n{rendered}"
    );

    // Search inside the preview (`/` -> `needle` -> Enter -> `n`).
    press_char(&mut app, '/');
    for ch in "needle".chars() {
        press_char(&mut app, ch);
    }
    press_key(&mut app, Key::Enter);
    assert_eq!(app.file_preview.as_ref().unwrap().matches.len(), 2);
    assert_eq!(app.file_preview.as_ref().unwrap().active_match, Some(0));
    press_char(&mut app, 'n');
    assert_eq!(app.file_preview.as_ref().unwrap().active_match, Some(1));

    // `c` copies resolved path with line range via OSC 52.
    press_char(&mut app, 'c');
    let osc52 = String::from_utf8_lossy(&host_bytes.lock().unwrap()).into_owned();
    let expected = crate::selection::osc52_sequence(b"/home/alice/repo/src/store.py:42-44");
    assert!(
        osc52.contains(&expected),
        "expected OSC 52 copy payload, got {osc52:?}"
    );

    // First Esc clears search query; second Esc closes the modal.
    press_key(&mut app, Key::Escape);
    assert!(app.file_preview.is_some());
    assert!(app.file_preview.as_ref().unwrap().query.is_empty());
    press_key(&mut app, Key::Escape);
    assert!(app.file_preview.is_none());
}

#[tokio::test]
async fn preview_edit_key_spawns_ephemeral_editor_popup_on_target_machine() {
    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"open ~/notes/guide.md:18 please");
    let PreviewHarness { mut app, .. } = app_for_pane("host-a/t1", "/home/alice/work", vt);

    let (rpc_tx, rpc_rx) = mpsc::channel(4);
    let (req_tx, mut req_rx) = mpsc::channel(16);
    let _server = serve(
        rpc_rx,
        req_tx,
        PREVIEW_METHODS,
        Arc::new(|req: &Value| match req["method"].as_str() {
            Some("machine.exec") => ran(0, false, "/home/alice\n", ""),
            Some("file.read") => Ok(json!({
                "text": "hello world\n",
                "first": 1,
                "last": 1,
                "lines": 1,
            })),
            Some("terminal.run") => Ok(json!({
                "terminal": {
                    "address": "host-a/t99",
                    "created_ms": 12345,
                    "cwd": "/home/alice/work",
                    "state": "live",
                    "labels": {"hc-tui.popup": "1"},
                }
            })),
            _ => rpc_error(-32601, "unknown_method"),
        }),
    );
    app.set_operations(testcore::shared_rpc_opener(rpc_tx));

    draw_to(&mut app, 100, 30);
    let rect = app.hit_map.panes[0].inner_rect;
    ctrl_click(&mut app, rect.x + 8, rect.y);
    recv_preview_response(&mut app).await;

    // Press `e` to upgrade into `$EDITOR` popup on `host-a`.
    press_char(&mut app, 'e');
    assert!(
        app.file_preview.is_none(),
        "preview modal closes when launching editor"
    );

    let mut run_params = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        if let Ok(Some(req)) = tokio::time::timeout(Duration::from_millis(200), req_rx.recv()).await
            && req["method"] == "terminal.run"
        {
            run_params = Some(req["params"].clone());
            break;
        }
    }
    let params = run_params.expect("expected terminal.run for editor popup");
    assert_eq!(params["on"], "host-a");
    assert_eq!(params["rm"], true);
    assert_eq!(params["labels"]["hc-tui.popup"], "1");
    let argv = params["argv"].as_array().expect("argv array");
    assert_eq!(argv[0], "sh");
    assert_eq!(argv[1], "-c");
    assert_eq!(argv[4], "/home/alice/notes/guide.md");
    assert_eq!(argv[5], "18");
}

#[tokio::test]
async fn preview_falls_back_to_machine_exec_and_rejects_binary_files() {
    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"see src/alpha.txt:2 and src/bin.dat:1");
    let PreviewHarness { mut app, .. } = app_for_pane("host-a/t1", "/srv/app", vt);

    let (rpc_tx, rpc_rx) = mpsc::channel(4);
    let (req_tx, _req_rx) = mpsc::channel(16);
    // Core advertises `machine.exec` only (no `file.read`).
    const EXEC_ONLY: &[&str] = &["machine.exec", "doc.get", "machine.list", "terminal.list"];
    let _server = serve(
        rpc_rx,
        req_tx,
        EXEC_ONLY,
        Arc::new(|req: &Value| {
            let argv = req["params"]["argv"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if argv.get(2).and_then(Value::as_str) == Some("printf %s \"$HOME\"") {
                return ran(0, false, "/home/alice\n", "");
            }
            let raw_path = argv.get(4).and_then(Value::as_str).unwrap_or("");
            if raw_path == "src/alpha.txt" {
                ran(
                    0,
                    false,
                    "OK\t12\t/srv/app/src/alpha.txt\nfirst\nsecond\n",
                    "",
                )
            } else {
                let mut payload = b"OK\t4\t/srv/app/src/bin.dat\n".to_vec();
                payload.extend_from_slice(&[0x89, b'P', b'N', 0x00]);
                Ok(json!({
                    "code": 0, "signal": null,
                    "stdout": crate::selection::base64_encode(&payload),
                    "stderr": "",
                    "truncated": false, "timed_out": false, "ms": 1,
                }))
            }
        }),
    );
    app.set_operations(testcore::shared_rpc_opener(rpc_tx));

    draw_to(&mut app, 100, 30);
    let rect = app.hit_map.panes[0].inner_rect;
    // Click `src/alpha.txt:2`.
    ctrl_click(&mut app, rect.x + 6, rect.y);
    recv_preview_response(&mut app).await;
    let rendered = buffer_text(&draw_to(&mut app, 100, 30));
    assert!(rendered.contains("second"), "{rendered}");

    // Close and click `src/bin.dat:1` -> clean binary refusal.
    press_key(&mut app, Key::Escape);
    ctrl_click(&mut app, rect.x + 26, rect.y);
    recv_preview_response(&mut app).await;
    let err_screen = buffer_text(&draw_to(&mut app, 100, 30));
    assert!(
        err_screen.contains("Binary or non-UTF-8 file cannot be previewed"),
        "{err_screen}"
    );
}

#[tokio::test]
async fn external_opener_guards_remote_files_unless_machine_placeholder_present() {
    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"edit src/main.rs:9 ok");
    let PreviewHarness {
        mut app,
        opened_ext,
        ..
    } = app_for_pane("t1", "/work/demo", vt);
    app.shell.file_link_action = FileLinkAction::External;
    app.shell.file_link_opener = vec!["code".into(), "--goto".into(), "{path}:{line}".into()];
    draw_to(&mut app, 100, 30);
    let rect = app.hit_map.panes[0].inner_rect;

    ctrl_click(&mut app, rect.x + 7, rect.y);
    assert_eq!(
        opened_ext.lock().unwrap().as_slice(),
        [vec![
            "code".to_owned(),
            "--goto".to_owned(),
            "/work/demo/src/main.rs:9".to_owned(),
        ]]
    );

    // On a remote pane without `{machine}`, External safely falls back to Preview.
    let mut vt_remote = hc_vt::Vt::new(80, 10, 1024);
    vt_remote.feed(b"edit src/main.rs:9 ok");
    let PreviewHarness {
        app: mut remote_app,
        opened_ext: remote_ext,
        ..
    } = app_for_pane("host-a/t1", "/srv/demo", vt_remote);
    remote_app.shell.file_link_action = FileLinkAction::External;
    remote_app.shell.file_link_opener =
        vec!["code".into(), "--goto".into(), "{path}:{line}".into()];
    draw_to(&mut remote_app, 100, 30);
    let r_rect = remote_app.hit_map.panes[0].inner_rect;

    ctrl_click(&mut remote_app, r_rect.x + 7, r_rect.y);
    assert!(remote_ext.lock().unwrap().is_empty());
    assert!(remote_app.file_preview.is_some());
    // Pressing `o` inside preview reports why remote external open was refused.
    press_char(&mut remote_app, 'o');
    assert_eq!(
        remote_app.notice.as_ref().map(|n| n.title.as_str()),
        Some("Remote file opener")
    );

    // With `{machine}` in template, remote External succeeds with substituted host.
    press_key(&mut remote_app, Key::Escape);
    remote_app.shell.file_link_opener = vec![
        "code".into(),
        "--remote".into(),
        "ssh-remote+{machine}".into(),
        "--goto".into(),
        "{path}:{line}".into(),
    ];
    ctrl_click(&mut remote_app, r_rect.x + 7, r_rect.y);
    assert_eq!(
        remote_ext.lock().unwrap().as_slice(),
        [vec![
            "code".to_owned(),
            "--remote".to_owned(),
            "ssh-remote+host-a".to_owned(),
            "--goto".to_owned(),
            "/srv/demo/src/main.rs:9".to_owned(),
        ]]
    );
}

#[tokio::test]
async fn ctrl_hover_shows_link_hint_while_plain_move_stays_zero_redraw() {
    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"see src/lib.rs:12 ok");
    let PreviewHarness { mut app, .. } = app_for_pane("t1", "/work", vt);
    draw_to(&mut app, 100, 30);
    let rect = app.hit_map.panes[0].inner_rect;

    // Plain mouse move does zero work and triggers no redraw.
    let plain = app.on_mouse(MouseInput {
        kind: MouseEventKind::Moved,
        col: rect.x + 6,
        row: rect.y,
        mods: Mods::NONE,
        sgr_position: None,
    });
    assert_eq!(plain, MouseOutcome::Unhandled);
    assert!(app.link_hover.is_none());

    // Ctrl+Hover shows the hint bar once, then stays silent on same link.
    let first_ctrl = app.on_mouse(MouseInput {
        kind: MouseEventKind::Moved,
        col: rect.x + 6,
        row: rect.y,
        mods: Mods::CTRL,
        sgr_position: None,
    });
    assert_eq!(first_ctrl, MouseOutcome::Changed);
    let bar_screen = buffer_text(&draw_to(&mut app, 100, 30));
    assert!(
        bar_screen.contains("LINK") && bar_screen.contains("src/lib.rs:12"),
        "{bar_screen}"
    );

    let same_link = app.on_mouse(MouseInput {
        kind: MouseEventKind::Moved,
        col: rect.x + 8,
        row: rect.y,
        mods: Mods::CTRL,
        sgr_position: None,
    });
    assert_eq!(same_link, MouseOutcome::Unhandled);

    // Releasing Ctrl clears the hover hint.
    let clear = app.on_mouse(MouseInput {
        kind: MouseEventKind::Moved,
        col: rect.x + 8,
        row: rect.y,
        mods: Mods::NONE,
        sgr_position: None,
    });
    assert_eq!(clear, MouseOutcome::Changed);
    assert!(app.link_hover.is_none());
}

#[test]
fn config_validates_file_link_action_and_opener() {
    let dir = crate::test_support::TestDir::new("hctui-file-link-config");
    let path = dir.join("config.toml");
    std::fs::write(&path, "[ui]\nfile_link_action = \"external\"\n").unwrap();
    let loaded = crate::config::load(&path);
    assert!(
        loaded
            .diagnostics
            .iter()
            .any(|d| d.contains("ui.file_link_opener")),
        "{:?}",
        loaded.diagnostics
    );

    std::fs::write(
        &path,
        "[ui]\nfile_link_action = \"editor\"\nfile_link_opener = [\"code\", \"--goto\", \"{path}:{line}\"]\n",
    )
    .unwrap();
    let ok = crate::config::load(&path);
    assert!(ok.diagnostics.is_empty(), "{:?}", ok.diagnostics);
    assert_eq!(ok.config.ui.file_link_action, FileLinkAction::Editor);
    assert_eq!(ok.config.ui.file_link_opener.len(), 3);
}

#[tokio::test]
async fn stale_preview_response_is_ignored_and_live_reload_updates_link_settings() {
    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"open src/one.rs:1 and src/two.rs:2");
    let PreviewHarness { mut app, .. } = app_for_pane("t1", "/work", vt);
    draw_to(&mut app, 100, 30);
    let rect = app.hit_map.panes[0].inner_rect;

    ctrl_click(&mut app, rect.x + 7, rect.y);
    let first_seq = app.file_preview.as_ref().unwrap().seq;
    // Clicking a second file increments seq; a stale reply for first_seq is ignored.
    press_key(&mut app, Key::Escape);
    ctrl_click(&mut app, rect.x + 24, rect.y);
    let second_seq = app.file_preview.as_ref().unwrap().seq;
    assert_ne!(first_seq, second_seq);

    app.on_file_preview_response(crate::app::file_preview_worker::ReadResponse {
        seq: first_seq,
        result: Ok(crate::app::file_preview_worker::LoadedPreview {
            resolved_path: "/work/src/one.rs".into(),
            home: None,
            content: crate::app::file_preview_worker::PreviewContent::Text {
                first_line: 1,
                total_lines: 1,
                lines: vec!["stale_content".into()],
                truncated: false,
            },
        }),
    });
    assert!(
        matches!(
            app.file_preview.as_ref().unwrap().status,
            crate::app::file_preview::FilePreviewStatus::Loading
        ),
        "stale reply must not overwrite the newer preview request"
    );

    // Live config reload updates file_link_action and file_link_opener.
    let dir = crate::test_support::TestDir::new("hctui-file-link-reload");
    let cfg = dir.join("config.toml");
    std::fs::write(
        &cfg,
        "[ui]\nfile_link_action = \"external\"\nfile_link_opener = [\"zed\", \"{path}:{line}\"]\n",
    )
    .unwrap();
    app.shell.local_config_path = cfg;
    app.reload_config();
    assert_eq!(app.shell.file_link_action, FileLinkAction::External);
    assert_eq!(app.shell.file_link_opener, vec!["zed", "{path}:{line}"]);
}

fn encode_test_png(width: u32, height: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(width, height, |x, y| {
        image::Rgba([(x * 40) as u8, (y * 60) as u8, 200, 255])
    });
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

fn encode_test_jpeg(width: u32, height: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([(x * 20) as u8, (y * 40) as u8, 120])
    });
    let mut out = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new(&mut out);
    image::ImageEncoder::write_image(
        encoder,
        img.as_raw(),
        width,
        height,
        image::ExtendedColorType::Rgb8,
    )
    .expect("encode jpeg");
    out
}

#[tokio::test]
async fn ctrl_click_local_png_renders_kitty_graphics_and_clears_on_close() {
    let dir = crate::test_support::TestDir::new("hctui-preview-png");
    let file = dir.join("sample.png");
    std::fs::write(&file, encode_test_png(64, 32)).unwrap();

    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"look at sample.png now");
    let PreviewHarness { mut app, .. } = app_for_pane("t1", dir.path().to_str().unwrap(), vt);
    app.shell.kitty_graphics = true;
    app.host_kitty_graphics = Some(true);
    app.host_facts.cell_px = Some((10, 20));
    draw_to(&mut app, 100, 30);
    let rect = app.hit_map.panes[0].inner_rect;

    ctrl_click(&mut app, rect.x + 10, rect.y);
    recv_preview_response(&mut app).await;
    let screen = buffer_text(&draw_to(&mut app, 100, 30));
    assert!(
        screen.contains("PNG") && screen.contains("64") && screen.contains("32"),
        "image sub-header should show format and dimensions:\n{screen}"
    );
    assert!(
        screen.contains("c copy path") && !screen.contains("e edit"),
        "image footer should omit text-only edit hint:\n{screen}"
    );
    assert_eq!(app.graphics_frame.len(), 1);
    let upload_cmds = String::from_utf8_lossy(&app.frame_graphics(false)).into_owned();
    assert!(upload_cmds.contains("\x1b_Ga=t"), "{upload_cmds:?}");
    assert!(upload_cmds.contains("\x1b_Ga=p"), "{upload_cmds:?}");

    // Closing the modal deletes the preview placement from the host terminal.
    press_key(&mut app, Key::Escape);
    assert!(app.file_preview.is_none());
    draw_to(&mut app, 100, 30);
    let clear_cmds = String::from_utf8_lossy(&app.frame_graphics(false)).into_owned();
    assert!(clear_cmds.contains("\x1b_Ga=d"), "{clear_cmds:?}");
}

/// The terminal popup is painted *under* the Quick Preview modal, and
/// popup terminals never draw images — so a popup behind the preview
/// neither covers nor crops the preview's whole placement. This pins the
/// scope decision: only `cover_popup_start` (the preview's own modal)
/// starts a content scope.
#[tokio::test]
async fn a_popup_behind_the_preview_neither_crops_nor_covers_its_image() {
    let dir = crate::test_support::TestDir::new("hctui-preview-popup");
    let file = dir.join("sample.png");
    std::fs::write(&file, encode_test_png(64, 32)).unwrap();

    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"look at sample.png now");
    let PreviewHarness { mut app, .. } = app_for_pane("t1", dir.path().to_str().unwrap(), vt);
    app.shell.kitty_graphics = true;
    app.host_kitty_graphics = Some(true);
    app.host_facts.cell_px = Some((10, 20));
    draw_to(&mut app, 100, 30);

    let rect = app.hit_map.panes[0].inner_rect;
    ctrl_click(&mut app, rect.x + 10, rect.y);
    recv_preview_response(&mut app).await;

    // A terminal popup opens over the pane. Paint order puts it under the
    // modal regardless of when it was opened; its pane never attaches in
    // this test — the popup frame's geometry and occlusion depend only on
    // the popup state, not the attach.
    let pane = app.new_pane();
    app.popup = Some(crate::app::popup::PopupState {
        pane,
        terminal: "t8".into(),
        width: None,
        height: None,
        owner_tab: app.projection.snapshot.focused_tab_id.clone(),
        persistent: false,
        key: None,
        created_ms: 8,
        seen: false,
        worker: None,
    });
    draw_to(&mut app, 100, 30);
    assert_eq!(
        app.graphics_frame.len(),
        1,
        "only the preview wants graphics"
    );
    let out = String::from_utf8_lossy(&app.frame_graphics(false)).into_owned();
    assert_eq!(
        out.matches("a=p,").count(),
        1,
        "the popup behind and the modal itself crop nothing: {out:?}"
    );
    assert!(!out.contains("a=d,"), "nothing deleted: {out:?}");
}

#[tokio::test]
async fn local_png_falls_back_to_halfblocks_when_the_probe_is_negative() {
    let dir = crate::test_support::TestDir::new("hctui-preview-probe-neg");
    let file = dir.join("sample.png");
    std::fs::write(&file, encode_test_png(64, 32)).unwrap();

    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"look at sample.png now");
    let PreviewHarness { mut app, .. } = app_for_pane("t1", dir.path().to_str().unwrap(), vt);
    // The setting is on but the host answered the graphics probe
    // negatively: kitty emission is gated off, so the modal must paint
    // the half-block fallback rather than an invisible kitty image.
    app.shell.kitty_graphics = true;
    app.host_kitty_graphics = Some(false);
    app.host_facts.cell_px = Some((10, 20));
    draw_to(&mut app, 100, 30);
    let rect = app.hit_map.panes[0].inner_rect;

    ctrl_click(&mut app, rect.x + 10, rect.y);
    recv_preview_response(&mut app).await;
    let screen = buffer_text(&draw_to(&mut app, 100, 30));
    assert!(
        screen.contains('\u{2580}'),
        "probe-negative host must paint the half-block fallback:\n{screen}"
    );
    let cmds = String::from_utf8_lossy(&app.frame_graphics(false)).into_owned();
    assert!(
        !cmds.contains("\x1b_G"),
        "no kitty bytes on a negative probe: {cmds:?}"
    );

    // The same holds while the probe is still unanswered.
    press_key(&mut app, Key::Escape);
    assert!(app.file_preview.is_none());
    app.host_kitty_graphics = None;
    ctrl_click(&mut app, rect.x + 10, rect.y);
    recv_preview_response(&mut app).await;
    let screen = buffer_text(&draw_to(&mut app, 100, 30));
    assert!(
        screen.contains('\u{2580}'),
        "unanswered probe must paint the half-block fallback:\n{screen}"
    );
    let cmds = String::from_utf8_lossy(&app.frame_graphics(false)).into_owned();
    assert!(
        !cmds.contains("\x1b_G"),
        "no kitty bytes before the probe answer: {cmds:?}"
    );
}

#[tokio::test]
async fn ctrl_click_remote_jpeg_uses_machine_exec_and_halfblock_fallback() {
    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"see sandbox:/srv/img/card.jpg ok");
    let PreviewHarness {
        mut app,
        host_bytes,
        ..
    } = app_for_pane("host-a/t1", "/srv/work", vt);
    app.shell.kitty_graphics = false;

    let jpeg = encode_test_jpeg(16, 8);
    let mut payload = format!("OK\t{}\t/srv/img/card.jpg\n", jpeg.len()).into_bytes();
    payload.extend_from_slice(&jpeg);
    let b64 = crate::selection::base64_encode(&payload);

    let (rpc_tx, rpc_rx) = mpsc::channel(4);
    let (req_tx, mut req_rx) = mpsc::channel(16);
    let _server = serve(
        rpc_rx,
        req_tx,
        PREVIEW_METHODS,
        Arc::new(move |req: &Value| match req["method"].as_str() {
            Some("machine.exec") => Ok(json!({
                "code": 0, "signal": null,
                "stdout": b64,
                "stderr": "",
                "truncated": false, "timed_out": false, "ms": 1,
            })),
            _ => rpc_error(-32601, "unknown_method"),
        }),
    );
    app.set_operations(testcore::shared_rpc_opener(rpc_tx));

    draw_to(&mut app, 100, 30);
    let rect = app.hit_map.panes[0].inner_rect;
    ctrl_click(&mut app, rect.x + 12, rect.y);
    recv_preview_response(&mut app).await;

    // Verify `sandbox:/srv/img/card.jpg` resolved cleanly without cwd prefix.
    let mut saw_exec = false;
    while let Ok(req) = req_rx.try_recv() {
        if req["method"] == "machine.exec" {
            assert_eq!(req["params"]["on"], "host-a");
            assert_eq!(req["params"]["argv"][4], "/srv/img/card.jpg");
            saw_exec = true;
        }
    }
    assert!(saw_exec, "expected machine.exec image fetch");

    let screen = buffer_text(&draw_to(&mut app, 100, 30));
    assert!(
        screen.contains("host-a") && screen.contains("/srv/img/card.jpg"),
        "{screen}"
    );
    assert!(
        screen.contains("JPG") && screen.contains("16") && screen.contains("8"),
        "{screen}"
    );
    assert!(
        screen.contains('\u{2580}'),
        "half-block fallback should paint upper-half block glyphs:\n{screen}"
    );

    // `c` copies the resolved image path via OSC 52.
    press_char(&mut app, 'c');
    let osc52 = String::from_utf8_lossy(&host_bytes.lock().unwrap()).into_owned();
    let expected = crate::selection::osc52_sequence(b"/srv/img/card.jpg");
    assert!(osc52.contains(&expected), "{osc52:?}");
}

#[cfg(unix)]
#[test]
fn remote_shell_scripts_expand_tilde_without_doubling_home() {
    use std::process::Command;

    use crate::app::file_preview_actions::EDITOR_SCRIPT;
    use crate::app::file_preview_audio::EXEC_AUDIO_CHUNK_SCRIPT;
    use crate::app::file_preview_fallback::EXEC_READ_SCRIPT;
    use crate::app::file_preview_image::EXEC_IMAGE_SCRIPT;

    let home = crate::test_support::TestDir::new("hctui-tilde-home");
    let cwd = crate::test_support::TestDir::new("hctui-tilde-cwd");
    let shots = home.join(".shots");
    std::fs::create_dir_all(&shots).unwrap();

    let img_path = shots.join("shot [1].png");
    let img_bytes = b"\x89PNG\r\n\x1a\npayload";
    std::fs::write(&img_path, img_bytes).unwrap();

    let aud_path = shots.join("cue.wav");
    let aud_bytes = b"RIFFdemoWAVE";
    std::fs::write(&aud_path, aud_bytes).unwrap();

    let txt_path = shots.join("note.txt");
    let txt_bytes = b"hello tilde\n";
    std::fs::write(&txt_path, txt_bytes).unwrap();

    let cwd_file = cwd.join("local.png");
    std::fs::write(&cwd_file, b"cwdpng").unwrap();

    let home_str = home.path().to_str().unwrap();
    let cwd_str = cwd.path().to_str().unwrap();

    // 1. Remote image reader with `~/...`, `$HOME/...`, and `$PWD/...`
    for (raw, expected_path, expected_body) in [
        (
            "~/.shots/shot [1].png",
            img_path.to_str().unwrap(),
            &img_bytes[..],
        ),
        (
            "$HOME/.shots/shot [1].png",
            img_path.to_str().unwrap(),
            &img_bytes[..],
        ),
        ("$PWD/local.png", cwd_file.to_str().unwrap(), b"cwdpng"),
    ] {
        let out = Command::new("sh")
            .args(["-c", EXEC_IMAGE_SCRIPT, "sh", raw, cwd_str, "1048576"])
            .env("HOME", home_str)
            .output()
            .expect("run EXEC_IMAGE_SCRIPT");
        assert!(out.status.success(), "{out:?}");
        let expected_hdr = format!("OK\t{}\t{expected_path}\n", expected_body.len());
        let mut expected = expected_hdr.into_bytes();
        expected.extend_from_slice(expected_body);
        assert_eq!(out.stdout, expected, "raw={raw}");
    }

    // 2. Remote chunked audio reader with `~/...`
    let aud_out = Command::new("sh")
        .args([
            "-c",
            EXEC_AUDIO_CHUNK_SCRIPT,
            "sh",
            "~/.shots/cue.wav",
            cwd_str,
            "1048576",
            "0",
            "16",
        ])
        .env("HOME", home_str)
        .output()
        .expect("run EXEC_AUDIO_CHUNK_SCRIPT");
    assert!(aud_out.status.success(), "{aud_out:?}");
    let mut expected_aud =
        format!("OK\t{}\t{}\n", aud_bytes.len(), aud_path.display()).into_bytes();
    expected_aud.extend_from_slice(aud_bytes);
    assert_eq!(aud_out.stdout, expected_aud);

    // 3. Remote text fallback reader with `~/...`
    let txt_out = Command::new("sh")
        .args([
            "-c",
            EXEC_READ_SCRIPT,
            "sh",
            "~/.shots/note.txt",
            cwd_str,
            "1048576",
        ])
        .env("HOME", home_str)
        .output()
        .expect("run EXEC_READ_SCRIPT");
    assert!(txt_out.status.success(), "{txt_out:?}");
    let mut expected_txt =
        format!("OK\t{}\t{}\n", txt_bytes.len(), txt_path.display()).into_bytes();
    expected_txt.extend_from_slice(txt_bytes);
    assert_eq!(txt_out.stdout, expected_txt);

    // 4. Ephemeral `$EDITOR` popup script with `~/...` (and trailing slash in HOME)
    let ed_out = Command::new("sh")
        .args([
            "-c",
            EDITOR_SCRIPT,
            "sh",
            "~/.shots/note.txt",
            "42",
            cwd_str,
        ])
        .env("HOME", format!("{home_str}/"))
        .env("VISUAL", "")
        .env("EDITOR", "printf %s")
        .output()
        .expect("run EDITOR_SCRIPT");
    assert!(ed_out.status.success(), "{ed_out:?}");
    assert_eq!(
        String::from_utf8_lossy(&ed_out.stdout),
        txt_path.to_str().unwrap()
    );
}

#[tokio::test]
async fn preview_soft_wraps_long_lines_to_modal_width_and_toggles_with_w() {
    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"inspect notes/long.md please");
    let PreviewHarness { mut app, .. } = app_for_pane("host-a/t1", "/home/alice/repo", vt);

    let long_tail = "TAIL_TOKEN_VISIBLE_AFTER_WRAP";
    let long_line = format!(
        "prefix_word {} {long_tail}",
        "segment ".repeat(16).trim_end()
    );
    let body_text = format!("{long_line}\nsecond_line_marker\n");
    let (rpc_tx, rpc_rx) = mpsc::channel(4);
    let (req_tx, _req_rx) = mpsc::channel(16);
    let _server = serve(
        rpc_rx,
        req_tx,
        PREVIEW_METHODS,
        Arc::new(move |req: &Value| match req["method"].as_str() {
            Some("machine.exec") => ran(0, false, "/home/alice\n", ""),
            Some("file.read") => Ok(json!({
                "text": body_text,
                "first": 1,
                "last": 2,
                "lines": 2,
            })),
            _ => rpc_error(-32601, "unknown_method"),
        }),
    );
    app.set_operations(testcore::shared_rpc_opener(rpc_tx));

    draw_to(&mut app, 70, 22);
    let rect = app.hit_map.panes[0].inner_rect;
    ctrl_click(&mut app, rect.x + 10, rect.y);
    recv_preview_response(&mut app).await;
    assert!(
        app.file_preview.as_ref().unwrap().wrap,
        "soft wrap must be enabled by default"
    );

    // At 70 columns, the long line wraps across multiple visual rows so the
    // tail token renders without horizontal panning and without `›` clipping.
    let wrapped = buffer_text(&draw_to(&mut app, 70, 22));
    assert!(
        wrapped.contains("prefix_word") && wrapped.contains(long_tail),
        "long line should wrap so both start and tail are visible:\n{wrapped}"
    );
    assert!(
        wrapped.contains("second_line_marker") && wrapped.contains("L1/2"),
        "logical line numbers and following lines must stay intact:\n{wrapped}"
    );
    assert!(
        !wrapped.contains('\u{203a}'),
        "wrapped mode should not clip lines with a right-overflow marker:\n{wrapped}"
    );

    // Narrowing further still wraps cleanly without losing the tail token.
    let narrow = buffer_text(&draw_to(&mut app, 48, 22));
    assert!(
        narrow.contains(long_tail),
        "narrower modal must re-wrap to keep the tail visible:\n{narrow}"
    );

    // Pressing `w` toggles off soft-wrap (clips long line with `›` and allows h/l pan).
    press_char(&mut app, 'w');
    assert!(!app.file_preview.as_ref().unwrap().wrap);
    let unwrapped = buffer_text(&draw_to(&mut app, 70, 22));
    assert!(
        !unwrapped.contains(long_tail) && unwrapped.contains('\u{203a}'),
        "unwrapped mode should clip long lines and show the overflow marker:\n{unwrapped}"
    );

    // Pressing `w` again restores automatic soft-wrapping.
    press_char(&mut app, 'w');
    assert!(app.file_preview.as_ref().unwrap().wrap);
    let rewrapped = buffer_text(&draw_to(&mut app, 70, 22));
    assert!(
        rewrapped.contains(long_tail),
        "toggling wrap back on should show wrapped tail again:\n{rewrapped}"
    );
}
