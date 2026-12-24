//! End-to-end and unit tests for built-in audio Quick Preview (`.wav`/`.mp3`/
//! `.ogg`/`.flac`), waveform rendering, playback controls, remote chunked fetch,
//! error handling, and deterministic temp-file/process cleanup.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hc_proto::watch::Link;
use hc_vt::{Action as KeyAction, Key, KeyInput, Mods};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::branch_probe_support::{rpc_error, serve};
use super::*;
use crate::app::file_preview::FilePreviewStatus;
use crate::app::file_preview_player::{
    AudioPlayerHandle, PlaybackPoll, PlaybackRequest, build_wav_header, format_audio_time,
    format_sample_rate, pcm_slice_range,
};
use crate::app::input::{MouseButton, MouseEventKind, MouseInput, TerminalKey};
use crate::config::FileLinkAction;
use crate::testcore;

const AUDIO_METHODS: &[&str] = &["machine.exec", "doc.get", "machine.list", "terminal.list"];

struct StubHandle {
    poll: Arc<Mutex<PlaybackPoll>>,
    stops: Arc<AtomicUsize>,
    stopped: bool,
}

impl AudioPlayerHandle for StubHandle {
    fn poll_status(&mut self) -> PlaybackPoll {
        self.poll.lock().unwrap().clone()
    }

    fn stop(&mut self) {
        if !self.stopped {
            self.stopped = true;
            self.stops.fetch_add(1, Ordering::SeqCst);
        }
    }
}

impl Drop for StubHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn encode_test_wav(sample_rate: u32, channels: u16, duration_secs: u32) -> Vec<u8> {
    let total_frames = usize::try_from(sample_rate * duration_secs).unwrap();
    let ch = usize::from(channels);
    let data_bytes = u32::try_from(total_frames * ch * 2).unwrap();
    let header = build_wav_header(sample_rate, channels, data_bytes);
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(&header);
    for frame in 0..total_frames {
        let phase = (frame as f64) * 2.0 * std::f64::consts::PI * 440.0 / f64::from(sample_rate);
        let env = 0.25 + 0.75 * (frame as f64 / total_frames.max(1) as f64);
        let sample = (phase.sin() * env * 20_000.0) as i16;
        for _ in 0..ch {
            out.extend_from_slice(&sample.to_le_bytes());
        }
    }
    out
}

fn audio_app_for_pane(pane_id: &str, cwd: &str, vt: hc_vt::Vt) -> (App, Arc<Mutex<Vec<u8>>>) {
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
            id: "core-fake-audio".into(),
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

    let bytes_hook = Arc::clone(&host_bytes);
    app.set_host_control(Box::new(move |bytes| {
        bytes_hook.lock().unwrap().extend_from_slice(bytes);
        Ok(())
    }));
    (app, host_bytes)
}

async fn recv_audio_response(app: &mut App) {
    let resp = tokio::time::timeout(Duration::from_secs(5), app.file_preview_rx.recv())
        .await
        .expect("audio preview response timed out")
        .expect("audio preview channel closed");
    app.on_file_preview_response(resp);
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

#[test]
fn audio_formatting_and_pcm_slice_helpers_stay_aligned() {
    assert_eq!(format_audio_time(0), "00:00");
    assert_eq!(format_audio_time(65_400), "01:05");
    assert_eq!(format_audio_time(3_661_000), "1:01:01");
    assert_eq!(format_sample_rate(44_100), "44.1 kHz");
    assert_eq!(format_sample_rate(48_000), "48 kHz");
    assert_eq!(format_sample_rate(22_050), "22.05 kHz");

    let req = PlaybackRequest {
        pcm_path: std::path::PathBuf::from("/tmp/none.pcm"),
        sample_rate: 44_100,
        channels: 2,
        pcm_bytes: 44_100 * 4 * 10,
        start_ms: 1_234,
    };
    let (offset, remaining) = pcm_slice_range(&req);
    assert_eq!(offset % 4, 0, "stereo offset must stay frame-aligned");
    assert_eq!(offset + remaining, req.pcm_bytes);

    let hdr = build_wav_header(44_100, 2, 1000);
    assert_eq!(&hdr[0..4], b"RIFF");
    assert_eq!(&hdr[8..12], b"WAVE");
    assert_eq!(&hdr[36..40], b"data");
    assert_eq!(u32::from_le_bytes(hdr[40..44].try_into().unwrap()), 1000);
}

#[tokio::test]
async fn ctrl_click_local_wav_decodes_autoplays_controls_and_cleans_temp_file() {
    let dir = crate::test_support::TestDir::new("hctui-preview-wav");
    let file = dir.join("sample.wav");
    std::fs::write(&file, encode_test_wav(8_000, 2, 12)).unwrap();

    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"listen to sample.wav now");
    let (mut app, host_bytes) = audio_app_for_pane("t1", dir.path().to_str().unwrap(), vt);
    // Audio links must still open built-in preview even when file_link_action = Editor.
    app.shell.file_link_action = FileLinkAction::Editor;

    let requests: Arc<Mutex<Vec<PlaybackRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let stops = Arc::new(AtomicUsize::new(0));
    let poll_state = Arc::new(Mutex::new(PlaybackPoll::Running));
    {
        let reqs = Arc::clone(&requests);
        let stops = Arc::clone(&stops);
        let poll = Arc::clone(&poll_state);
        app.audio_player_spawner = Arc::new(move |req| {
            reqs.lock().unwrap().push(req);
            Ok(Box::new(StubHandle {
                poll: Arc::clone(&poll),
                stops: Arc::clone(&stops),
                stopped: false,
            }))
        });
    }

    draw_to(&mut app, 100, 30);
    let rect = app.hit_map.panes[0].inner_rect;
    ctrl_click(&mut app, rect.x + 12, rect.y);
    recv_audio_response(&mut app).await;

    let pcm_path = match &app.file_preview.as_ref().unwrap().status {
        FilePreviewStatus::Audio(track) => track.loaded.pcm_path().to_path_buf(),
        _ => panic!("expected audio preview status"),
    };
    assert!(
        pcm_path.exists(),
        "decoded PCM buffer should exist while open"
    );
    assert!(app.audio_preview_deadline().is_some());

    let screen = buffer_text(&draw_to(&mut app, 100, 30));
    assert!(
        screen.contains("WAV") && screen.contains("8 kHz") && screen.contains("Stereo"),
        "audio sub-header missing metadata:\n{screen}"
    );
    assert!(
        screen.contains("00:12") && screen.contains("Playing"),
        "audio body missing duration/playing badge:\n{screen}"
    );
    assert!(
        screen.contains("space play/pause") && !screen.contains("e edit"),
        "audio footer should show playback controls:\n{screen}"
    );
    assert!(
        screen
            .chars()
            .any(|c| ('\u{2581}'..='\u{2588}').contains(&c)),
        "waveform blocks should render in modal:\n{screen}"
    );
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert_eq!(requests.lock().unwrap()[0].start_ms, 0);

    // Right arrow seeks +5s and restarts playback from the new position.
    press_key(&mut app, Key::ArrowRight);
    assert_eq!(stops.load(Ordering::SeqCst), 1);
    assert_eq!(requests.lock().unwrap().len(), 2);
    assert!(requests.lock().unwrap()[1].start_ms >= 5_000);

    // Space pauses playback, stops the backend child, and clears the idle timer.
    press_key(&mut app, Key::Char(' '));
    assert_eq!(stops.load(Ordering::SeqCst), 2);
    assert!(app.audio_preview_deadline().is_none());
    let paused_screen = buffer_text(&draw_to(&mut app, 100, 30));
    assert!(paused_screen.contains("Paused"), "{paused_screen}");

    // Clicking the middle of the seek bar jumps to ~6s while staying paused.
    let seek_bar = app.file_preview_hits.audio_seek_bar;
    assert!(!seek_bar.is_empty());
    app.on_mouse(MouseInput {
        kind: MouseEventKind::Down(MouseButton::Left),
        col: seek_bar.x + seek_bar.width / 2,
        row: seek_bar.y + seek_bar.height.saturating_sub(1),
        mods: Mods::NONE,
        sgr_position: None,
    });
    assert!(app.audio_preview_deadline().is_none());

    // `r` replays from 00:00.
    press_key(&mut app, Key::Char('r'));
    assert_eq!(requests.lock().unwrap().last().unwrap().start_ms, 0);
    assert!(app.audio_preview_deadline().is_some());

    // `c` copies the resolved audio path via OSC 52.
    press_key(&mut app, Key::Char('c'));
    let osc52 = String::from_utf8_lossy(&host_bytes.lock().unwrap()).into_owned();
    let expected = crate::selection::osc52_sequence(file.to_str().unwrap().as_bytes());
    assert!(osc52.contains(&expected), "{osc52:?}");

    // Natural finish via tick transitions to Finished and clears the idle timer.
    *poll_state.lock().unwrap() = PlaybackPoll::Finished;
    let due = app.audio_preview_deadline().unwrap() + Duration::from_millis(1);
    assert!(app.tick_audio_preview(due));
    assert!(app.audio_preview_deadline().is_none());
    let done_screen = buffer_text(&draw_to(&mut app, 100, 30));
    assert!(done_screen.contains("Finished"), "{done_screen}");

    // Closing the modal removes the temporary PCM file immediately.
    press_key(&mut app, Key::Escape);
    assert!(app.file_preview.is_none());
    assert!(
        !pcm_path.exists(),
        "temporary decoded PCM file must be deleted on modal close"
    );
}

#[tokio::test]
async fn ctrl_click_remote_wav_fetches_chunked_and_surfaces_playback_error() {
    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"play sandbox:/srv/audio/cue.wav now");
    let (mut app, _) = audio_app_for_pane("host-b/t1", "/srv/work", vt);
    app.audio_player_spawner = Arc::new(|_| Err("No host audio player found".into()));

    let wav = encode_test_wav(8_000, 1, 2);
    let split = wav.len() / 2;
    let total = wav.len();
    let chunk0 = {
        let mut p = format!("OK\t{total}\t/srv/audio/cue.wav\n").into_bytes();
        p.extend_from_slice(&wav[..split]);
        crate::selection::base64_encode(&p)
    };
    let chunk1 = {
        let mut p = format!("OK\t{total}\t/srv/audio/cue.wav\n").into_bytes();
        p.extend_from_slice(&wav[split..]);
        crate::selection::base64_encode(&p)
    };

    let (rpc_tx, rpc_rx) = mpsc::channel(4);
    let (req_tx, mut req_rx) = mpsc::channel(16);
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_cb = Arc::clone(&calls);
    let _server = serve(
        rpc_rx,
        req_tx,
        AUDIO_METHODS,
        Arc::new(move |req: &Value| match req["method"].as_str() {
            Some("machine.exec") => {
                let n = calls_cb.fetch_add(1, Ordering::SeqCst);
                let b64 = if n == 0 {
                    chunk0.clone()
                } else {
                    chunk1.clone()
                };
                Ok(json!({
                    "code": 0, "signal": null,
                    "stdout": b64,
                    "stderr": "",
                    "truncated": false, "timed_out": false, "ms": 1,
                }))
            }
            _ => rpc_error(-32601, "unknown_method"),
        }),
    );
    app.set_operations(testcore::shared_rpc_opener(rpc_tx));

    draw_to(&mut app, 100, 30);
    let rect = app.hit_map.panes[0].inner_rect;
    ctrl_click(&mut app, rect.x + 12, rect.y);
    recv_audio_response(&mut app).await;

    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "expected 2 chunked fetches"
    );
    let mut exec_targets = Vec::new();
    while let Ok(req) = req_rx.try_recv() {
        if req["method"] == "machine.exec" {
            exec_targets.push((
                req["params"]["on"].as_str().unwrap_or("").to_owned(),
                req["params"]["argv"][4].as_str().unwrap_or("").to_owned(),
            ));
        }
    }
    assert_eq!(exec_targets.len(), 2);
    assert_eq!(
        exec_targets[0],
        ("host-b".into(), "/srv/audio/cue.wav".into())
    );

    let screen = buffer_text(&draw_to(&mut app, 100, 30));
    assert!(
        screen.contains("host-b") && screen.contains("/srv/audio/cue.wav"),
        "{screen}"
    );
    assert!(
        screen.contains("WAV") && screen.contains("Mono") && screen.contains("00:02"),
        "{screen}"
    );
    assert!(
        screen.contains("Playback error") && screen.contains("No host audio player found"),
        "{screen}"
    );
    assert!(app.audio_preview_deadline().is_none());

    // Dropping the modal cleans up its temporary PCM buffer.
    let pcm_path = match &app.file_preview.as_ref().unwrap().status {
        FilePreviewStatus::Audio(track) => track.loaded.pcm_path().to_path_buf(),
        _ => panic!("expected audio preview status"),
    };
    app.file_preview = None;
    assert!(!pcm_path.exists());
}

#[tokio::test]
async fn ctrl_click_corrupted_mp3_shows_decode_error() {
    let dir = crate::test_support::TestDir::new("hctui-preview-bad-mp3");
    let file = dir.join("broken.mp3");
    std::fs::write(&file, b"not a valid mp3 stream").unwrap();

    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"open broken.mp3");
    let (mut app, _) = audio_app_for_pane("t1", dir.path().to_str().unwrap(), vt);

    draw_to(&mut app, 100, 30);
    let rect = app.hit_map.panes[0].inner_rect;
    ctrl_click(&mut app, rect.x + 8, rect.y);
    recv_audio_response(&mut app).await;

    let screen = buffer_text(&draw_to(&mut app, 100, 30));
    assert!(
        screen.contains("Unsupported or corrupted audio file")
            || screen.contains("Failed to")
            || screen.contains("no playable samples"),
        "expected decode error in modal:\n{screen}"
    );
    assert!(app.audio_preview_deadline().is_none());
}

fn minimal_test_mp3() -> Vec<u8> {
    // Two valid MPEG-1 Layer III 32 kbps / 44.1 kHz mono frames (104 bytes each).
    const HEAD: [u8; 21] = [
        0xff, 0xfb, 0x10, 0xc4, 0x00, 0x03, 0xc0, 0x00, 0x01, 0xa4, 0x00, 0x00, 0x00, 0x20, 0x00,
        0x00, 0x34, 0x80, 0x00, 0x00, 0x04,
    ];
    let mut frame = Vec::with_capacity(104);
    frame.extend_from_slice(&HEAD);
    frame.resize(104, 0x55);
    let mut out = Vec::with_capacity(208);
    out.extend_from_slice(&frame);
    out.extend_from_slice(&frame);
    out
}

#[tokio::test]
async fn ctrl_click_local_mp3_decodes_mpeg_frames_and_cleans_up() {
    let dir = crate::test_support::TestDir::new("hctui-preview-mp3");
    let file = dir.join("clip.mp3");
    std::fs::write(&file, minimal_test_mp3()).unwrap();

    let mut vt = hc_vt::Vt::new(80, 10, 1024);
    vt.feed(b"check clip.mp3 here");
    let (mut app, _) = audio_app_for_pane("t1", dir.path().to_str().unwrap(), vt);

    draw_to(&mut app, 100, 30);
    let rect = app.hit_map.panes[0].inner_rect;
    ctrl_click(&mut app, rect.x + 8, rect.y);
    recv_audio_response(&mut app).await;

    let pcm_path = match &app.file_preview.as_ref().unwrap().status {
        FilePreviewStatus::Audio(track) => {
            assert_eq!(track.loaded.format_label, "MP3");
            assert_eq!(track.loaded.sample_rate, 44_100);
            assert_eq!(track.loaded.channels, 1);
            assert!(track.loaded.pcm_bytes > 0);
            track.loaded.pcm_path().to_path_buf()
        }
        _ => panic!("expected MP3 audio preview status"),
    };
    let screen = buffer_text(&draw_to(&mut app, 100, 30));
    assert!(
        screen.contains("MP3") && screen.contains("44.1 kHz") && screen.contains("Mono"),
        "{screen}"
    );
    app.file_preview = None;
    assert!(!pcm_path.exists());
}
