//! hc-tui only: `Enter` or a click in the machines popup runs `hc machine
//! login`, which also connects, in a popup terminal for a remote machine that
//! is not online. A `--via` machine is only connected.
use super::endpoint_nav::{app_multi, remote, spaced_term};
use super::floats::{core_id, run_reply, settle};
use super::m4s2::{operations, pending};
use super::machines_popup::{fleet, open_popup, press, rows, select, selected};
use super::*;
use crate::app::input::{MouseButton, MouseEventKind};
use crate::app::machines::login_line;
use crate::sidebar::fixture::{machine, term};
use hc_vt::{Key, Mods};
use serde_json::{Value, json};

/// Answers one request of `method` and hands back its params.
pub(super) async fn one_request(
    mut rx: mpsc::Receiver<crate::testcore::FakeCore>,
    method: &'static str,
    reply: Value,
) -> Value {
    let mut core = rx.recv().await.unwrap();
    core.read_hello().await;
    core.answer_hello(true, &[method], &[]).await;
    let request = core.read_request().await;
    assert_eq!(request["method"], method);
    core.reply(&request["id"], reply).await;
    request["params"].clone()
}

/// Presses Enter `steps` rows below Local and returns the `terminal.run`
/// params the core got.
async fn start_login(app: &mut App, steps: usize) -> Value {
    let rx = operations(app);
    core_id(app, "core-fake-1");
    let server = tokio::spawn(one_request(rx, "terminal.run", run_reply("t9", 9)));
    open_popup(app);
    select(app, steps);
    press(app, Key::Enter);
    settle(app).await;
    server.await.unwrap()
}

#[tokio::test]
async fn enter_on_any_remote_machine_that_is_not_online_opens_the_login() {
    for state in ["unreachable", "needs_login", "connecting", "some_new_state"] {
        let mut app = app_multi(vec![], vec![machine("host-b", state)]);
        pending(&mut app);
        app.area = (80, 24);
        let params = start_login(&mut app, 1).await;
        assert_eq!(params["line"], login_line("host-b"), "{state}");
        assert_eq!(app.popup.as_ref().expect(state).terminal, "t9");
    }
}

#[tokio::test]
async fn enter_does_nothing_while_hc_tuis_own_link_to_the_core_is_down() {
    // Every remote reads reconnecting or attention then, whatever its state.
    for down in ["stream", "rpc"] {
        let mut app = fleet();
        let _rx = operations(&mut app);
        if down == "stream" {
            app.view.inventory_mut().set_offline(true);
        } else {
            app.view.rpc = hc_proto::watch::Link::Offline {
                attempt: 2,
                error: "closed".into(),
            };
        }
        app.refresh_projection();
        open_popup(&mut app);
        select(&mut app, 2);
        press(&mut app, Key::Enter);
        assert_eq!(app.pending_actions, 0, "{down}");
        assert!(app.popup_pending.is_none(), "{down}");
        assert!(app.machine_login.is_none(), "{down}");
    }
}

#[tokio::test]
async fn the_login_runs_on_the_core_machine() {
    let mut app = fleet();
    // A focused remote pane must not move the login off the core.
    app.view.inventory_mut().replace(2, vec![term("host-a/t3")]);
    app.focused = Some("host-a/t3".into());
    app.refresh_projection();
    let params = start_login(&mut app, 3).await;
    assert_eq!(params["line"], login_line("host-c"));
    assert!(params.get("on").is_none_or(Value::is_null), "{params}");
    assert!(params["env"].get("HC_SESSION").is_none(), "{params}");
}

#[tokio::test]
async fn the_login_terminal_is_wide_enough_to_keep_a_url_on_one_line() {
    let mut app = fleet();
    // At 80x24, over the sidebar: the pane area alone would give about 50.
    let params = start_login(&mut app, 3).await;
    assert_eq!(params["size"]["cols"], 77, "{params}");
    // Drawing refits the popup; it must not shrink back.
    publish_login_terminal(&mut app, 2);
    draw_to(&mut app, 80, 24);
    let popup = app.popup.as_ref().expect("login terminal");
    assert_eq!(popup.pane.allocated_size().0, 77);
}

#[tokio::test]
async fn clicking_a_row_activates_it() {
    let mut app = fleet();
    let rx = operations(&mut app);
    let server = tokio::spawn(one_request(rx, "terminal.run", run_reply("t9", 9)));
    open_popup(&mut app);
    draw_to(&mut app, 80, 24);
    let (rect, id) = app.hit_map.machine_rows[2].clone();
    assert_eq!(id, remote("host-b"));
    app.on_input(
        input::UiEvent::Mouse(input::MouseInput {
            kind: MouseEventKind::Down(MouseButton::Left),
            col: rect.x,
            row: rect.y,
            mods: Mods::NONE,
            sgr_position: None,
        }),
        80,
    );
    assert_eq!(selected(&app), remote("host-b"));
    settle(&mut app).await;
    assert_eq!(server.await.unwrap()["line"], login_line("host-b"));
}

#[tokio::test]
async fn enter_on_a_via_machine_that_is_down_only_connects_it() {
    for state in ["unreachable", "needs_login", "connecting"] {
        let mut via = machine("host-b", state);
        via.via = true;
        let mut app = app_multi(vec![], vec![via]);
        pending(&mut app);
        app.area = (80, 24);
        let rx = operations(&mut app);
        let server = tokio::spawn(one_request(rx, "machine.connect", json!({})));
        open_popup(&mut app);
        select(&mut app, 1);
        press(&mut app, Key::Enter);
        assert!(app.popup_pending.is_none(), "{state}");
        settle(&mut app).await;
        assert_eq!(server.await.unwrap(), json!({"machine": "host-b"}));
        assert!(app.machines.is_some(), "{state}");
    }
}

/// The login terminal `t9` as the core lists it.
pub(super) fn publish_login_terminal(app: &mut App, rev: u64) {
    let mut login = term("t9");
    login.created_ms = 9;
    app.view
        .inventory_mut()
        .replace(rev, vec![spaced_term("t1", "one"), login]);
    app.reconcile_published_view();
}

/// Removes the login terminal, as the core does when its program ends, and
/// returns every method hc-tui then calls.
pub(super) async fn end_login_terminal(app: &mut App) -> Vec<String> {
    let mut rx = operations(app);
    let (seen, mut methods) = mpsc::unbounded_channel();
    let server = tokio::spawn(async move {
        let mut core = rx.recv().await.unwrap();
        core.read_hello().await;
        core.answer_hello(true, &["machine.connect", "terminal.get"], &[])
            .await;
        loop {
            let request = core.read_request().await;
            let method = request["method"].as_str().unwrap().to_owned();
            seen.send(method).unwrap();
            core.reply(&request["id"], json!({})).await;
        }
    });
    app.view
        .inventory_mut()
        .replace(9, vec![spaced_term("t1", "one")]);
    app.reconcile_published_view();
    while app.pending_actions > 0 {
        settle(app).await;
    }
    server.abort();
    std::iter::from_fn(|| methods.try_recv().ok()).collect()
}

#[tokio::test]
async fn closing_the_login_terminal_returns_to_the_popup_without_connecting() {
    let mut app = fleet();
    start_login(&mut app, 3).await;
    publish_login_terminal(&mut app, 2);
    assert!(app.popup.is_some());

    // `hc machine login` has already connected the machine.
    let methods = end_login_terminal(&mut app).await;
    assert!(
        !methods.contains(&"machine.connect".to_owned()),
        "{methods:?}"
    );
    assert!(app.popup.is_none());
    assert!(app.machine_login.is_none());
    assert_eq!(selected(&app), remote("host-c"));
    assert_eq!(rows(&mut app).len(), 5);
}

#[tokio::test]
async fn a_tab_switch_keeps_the_login_terminal() {
    let mut app = fleet();
    start_login(&mut app, 3).await;
    publish_login_terminal(&mut app, 2);

    // Another client moves the focus, or the tab under the popup closes.
    app.projection.snapshot.focused_tab_id = Some("tab-b".into());
    app.reconcile_popups();
    assert!(app.popup.is_some());
}

#[tokio::test]
async fn committed_text_goes_to_the_login_terminal() {
    let mut app = fleet();
    start_login(&mut app, 3).await;
    // Unlisted, the popup's pane refuses input.
    publish_login_terminal(&mut app, 2);
    app.host_reports_all_keys = true;
    let mut key = input::TerminalKey::new(hc_vt::KeyInput {
        key: Key::Char('界'),
        mods: Mods::NONE,
        action: hc_vt::Action::Press,
    });
    key.text_commit = Some("界".into());
    key.vt_bytes = "界".into();

    assert_eq!(app.host_text_commit(&key).as_deref(), Some("界"));
    app.on_key(key, 80);
    let popup = app.popup.as_ref().expect("login terminal");
    assert_eq!(popup.pane.pending_encoded(), "界".as_bytes());
    assert!(app.pane.pending_encoded().is_empty());
}

/// Runs the login line under `sh` with `stub` standing in for `hc`; stdin
/// is one Enter.
#[cfg(unix)]
fn run_login_line(machine: &str, stub: &str, env: &[(&str, &str)]) -> String {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    let run = RUNS.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("hctui-login-{}-{run}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let hc = dir.join("hc");
    std::fs::write(&hc, format!("#!/bin/sh\n{stub}\n")).unwrap();
    std::fs::set_permissions(&hc, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var("PATH").unwrap();
    let mut child = Command::new("sh")
        .args(["-c", &login_line(machine)])
        .env("PATH", format!("{}:{path}", dir.display()))
        .env_remove("HC_SOCKET")
        .env_remove("HC_TERMINAL_SOCKET")
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // A successful login may exit before reading it.
    let _ = child.stdin.take().unwrap().write_all(b"\n");
    let output = child.wait_with_output().unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    String::from_utf8(output.stdout).unwrap()
}

#[cfg(unix)]
#[test]
fn the_login_line_passes_the_name_through_unchanged() {
    let name = r#"a'; echo injected; '$(id) \x"#;
    let output = run_login_line(name, r#"printf '[%s]' "$@""#, &[]);
    assert_eq!(output, format!("[machine][login][{name}]"));
}

#[cfg(unix)]
#[test]
fn the_login_targets_the_session_of_its_terminal() {
    let socket =
        |env: &[(&str, &str)]| run_login_line("host-b", r#"printf %s "${HC_SOCKET-unset}""#, env);
    let terminal = ("HC_TERMINAL_SOCKET", "/run/scratch/hc.sock");
    assert_eq!(socket(&[terminal]), "/run/scratch/hc.sock");
    let chosen = ("HC_SOCKET", "/run/other/hc.sock");
    assert_eq!(socket(&[terminal, chosen]), "/run/other/hc.sock");
    assert_eq!(socket(&[("HC_TERMINAL_SOCKET", "")]), "unset");
    assert_eq!(socket(&[]), "unset");
}

#[cfg(unix)]
#[test]
fn only_a_failed_login_waits_on_screen() {
    let failed = run_login_line("host-b", "exit 1", &[]);
    assert!(failed.contains("Press Enter to close"), "{failed:?}");
    assert_eq!(run_login_line("host-b", "exit 0", &[]), "");
}
