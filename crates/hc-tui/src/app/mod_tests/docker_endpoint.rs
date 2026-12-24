//! Client behavior tests for `Endpoint::Docker`: branch-home suppression,
//! `terminal.put` / chunked clipboard image uploads, `{machine}` expansion
//! precedence, and isolated preferences vs same-named SSH hosts.

use std::ffi::OsString;
use std::sync::{Arc, Mutex};

use hc_proto::endpoint::{Endpoint, Env, docker, remote};
use hc_proto::watch::Link;
use hc_vt::{Action as KeyAction, Mods};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::branch_probe_support::{
    Answers, HOME, METHODS, execs, local_branch, next_reply, publish, ran, serve,
};
use super::image_paste::{
    PNG, core_id, ctrl_v, get_reply, operations, pending, png_image, press_key, settle, settle_read,
};
use super::waiting::waiting_app;
use super::*;
use crate::app::input::{MouseButton, MouseEventKind, MouseInput};
use crate::cli_endpoint::{apply_endpoint_app, apply_endpoint_shell};
use crate::config::FileLinkAction;
use crate::test_support::TestDir;

fn env_with(pairs: &[(&str, &str)]) -> Env {
    pairs
        .iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect()
}

fn docker_ep(target: &str, session: &str) -> Endpoint {
    Endpoint::Docker(docker(target, session).unwrap())
}

#[tokio::test]
async fn docker_endpoint_suppresses_branch_home_even_when_host_home_matches() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let answers: Answers = Arc::new(|_| {
        ran(
            0,
            false,
            "/home/user\n/home/user/.git\n/home/user/.git\nmain\n",
            "",
        )
    });
    let serve = serve(rpc_rx, requests, METHODS, answers);

    let ep = docker_ep("docker://alice@dev-box", "default");
    apply_endpoint_app(&mut app, &ep, &env_with(&[("HOME", HOME)]));

    let mut home = crate::sidebar::fixture::term("t1");
    home.cwd = HOME.into();
    publish(&mut app, vec![home], &[]);
    next_reply(&mut app).await;
    assert_eq!(local_branch(&app).as_deref(), Some("main"));
    let sent = execs(&mut recorded);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["on"], Value::Null);
    assert_eq!(sent[0]["argv"][2], HOME);
    serve.abort();
}

#[tokio::test]
async fn docker_endpoint_uploads_clipboard_image_via_terminal_put() {
    let mut app = app_with(&["t1"]);
    pending(&mut app);
    app.image_paste_reader = Arc::new(png_image);
    apply_endpoint_app(
        &mut app,
        &docker_ep("docker://dev-box", "work"),
        &env_with(&[]),
    );
    app.reconcile_published_view();

    let mut rx = operations(&mut app);
    core_id(&mut app, "core-fake-1");
    let server = tokio::spawn(async move {
        let mut core = rx.recv().await.unwrap();
        core.read_hello().await;
        core.answer_hello(true, &["terminal.get", "terminal.put"], &[])
            .await;
        let get = core.read_request().await;
        assert_eq!(get["method"], "terminal.get");
        core.reply(&get["id"], get_reply("t1", 0)).await;
        let put = core.read_request().await;
        assert_eq!(put["method"], "terminal.put");
        assert_eq!(put["params"]["terminal"], "t1");
        assert_eq!(
            put["params"]["data"],
            json!(crate::selection::base64_encode(PNG))
        );
        core.reply(&put["id"], json!({"path": "/tmp/container-shot.png"}))
            .await;
    });

    press_key(&mut app, ctrl_v(KeyAction::Press));
    assert_eq!(app.pane.input_backlog().0, 0);
    settle_read(&mut app).await;
    settle(&mut app).await;
    server.await.unwrap();
    assert_eq!(app.pane.input_backlog().0, 1);
}

#[tokio::test]
async fn docker_endpoint_uploads_clipboard_image_via_put_chunks_when_advertised() {
    let mut app = app_with(&["t1"]);
    pending(&mut app);
    app.image_paste_reader = Arc::new(png_image);
    apply_endpoint_app(
        &mut app,
        &docker_ep("docker://alice@dev-box", "work"),
        &env_with(&[]),
    );
    app.view.features = vec![hc_proto::hello::feature::PUT_CHUNKS.into()];
    app.reconcile_published_view();

    let mut rx = operations(&mut app);
    core_id(&mut app, "core-fake-1");
    let server = tokio::spawn(async move {
        let mut core = rx.recv().await.unwrap();
        core.read_hello().await;
        core.answer_hello(
            true,
            &[
                "terminal.get",
                "terminal.put_begin",
                "terminal.put_chunk",
                "terminal.put_finish",
            ],
            &[hc_proto::hello::feature::PUT_CHUNKS],
        )
        .await;
        let get = core.read_request().await;
        assert_eq!(get["method"], "terminal.get");
        core.reply(&get["id"], get_reply("t1", 0)).await;

        let begin = core.read_request().await;
        assert_eq!(begin["method"], "terminal.put_begin");
        assert_eq!(begin["params"]["terminal"], "t1");
        assert_eq!(begin["params"]["bytes"], json!(PNG.len()));
        core.reply(&begin["id"], json!({})).await;

        let chunk = core.read_request().await;
        assert_eq!(chunk["method"], "terminal.put_chunk");
        assert_eq!(
            chunk["params"]["data"],
            json!(crate::selection::base64_encode(PNG))
        );
        core.reply(&chunk["id"], json!({"bytes": PNG.len()})).await;

        let finish = core.read_request().await;
        assert_eq!(finish["method"], "terminal.put_finish");
        core.reply(&finish["id"], json!({"path": "/tmp/chunked-shot.png"}))
            .await;
    });

    press_key(&mut app, ctrl_v(KeyAction::Press));
    settle_read(&mut app).await;
    settle(&mut app).await;
    server.await.unwrap();
    assert_eq!(app.pane.input_backlog().0, 1);
}

#[tokio::test]
async fn docker_endpoint_machine_placeholder_precedence_for_primary_and_linked_panes() {
    let setup = |pane_id: &str, cwd: &str| {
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
        let mut vt = hc_vt::Vt::new(80, 10, 1024);
        vt.feed(b"edit src/main.rs:9 ok");
        app.pane.install_vt(vt);

        apply_endpoint_app(
            &mut app,
            &docker_ep("docker://alice@dev-box", "work"),
            &env_with(&[]),
        );
        app.shell.file_link_action = FileLinkAction::External;
        app.shell.file_link_opener = vec![
            "open-remote".into(),
            "{machine}".into(),
            "{path}:{line}".into(),
        ];
        let opened = Arc::new(Mutex::new(Vec::new()));
        let hook = Arc::clone(&opened);
        app.open_external = Arc::new(move |argv: &[String]| {
            hook.lock().unwrap().push(argv.to_vec());
            Ok(())
        });

        draw_to(&mut app, 100, 30);
        let rect = app.hit_map.panes[0].inner_rect;
        app.on_mouse(MouseInput {
            kind: MouseEventKind::Down(MouseButton::Left),
            col: rect.x + 7,
            row: rect.y,
            mods: Mods::CTRL,
            sgr_position: None,
        });
        opened.lock().unwrap().clone()
    };

    assert_eq!(
        setup("t1", "/work/demo"),
        vec![vec![
            "open-remote".to_owned(),
            "docker://alice@dev-box".to_owned(),
            "/work/demo/src/main.rs:9".to_owned(),
        ]]
    );
    assert_eq!(
        setup("host-b/t1", "/srv/demo"),
        vec![vec![
            "open-remote".to_owned(),
            "host-b".to_owned(),
            "/srv/demo/src/main.rs:9".to_owned(),
        ]]
    );
}

#[test]
fn docker_preferences_isolate_from_same_named_ssh_host() {
    let dir = TestDir::new("hctui-docker-app-prefs");
    let env = env_with(&[("XDG_STATE_HOME", dir.to_str().unwrap())]);
    let config = crate::config::Config::default();
    let shell = || {
        crate::chrome::ClientShellConfig::from_config(
            &config,
            None,
            None,
            std::path::PathBuf::new(),
        )
    };
    let ssh_ep = Endpoint::Remote(remote("dev-box", "work").unwrap());
    let docker_ep = docker_ep("docker://dev-box", "work");

    let ssh_shell = apply_endpoint_shell(shell(), &ssh_ep, &env);
    let docker_shell = apply_endpoint_shell(shell(), &docker_ep, &env);
    assert_ne!(ssh_shell.preferences_path, docker_shell.preferences_path);
}
