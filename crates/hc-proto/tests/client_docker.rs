//! End-to-end `hc-proto` client, shared `AttachConn`, and `Subscription`
//! tests over `Endpoint::Docker` using scripted fake `docker` helpers.
#![cfg(unix)]

mod common;

use common::attach::{observer, params};
use common::docker_pin::{MovingConfig, pinned_ep};
use common::fakecore;
use common::scratch::TestDir;
use common::subscribe;
use hc_proto::client::{AttachConn, Client, Error as ClientError, Output};
use hc_proto::endpoint::{self, Endpoint};
use hc_proto::events::ServerNotification;
use hc_proto::frame::Frame;
use hc_proto::subscribe::Subscription;
use hc_proto::terminal::ListParams;
use hc_proto::transport;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(15);

/// Methods the fake core offers. `rpc.discover` is left out so the client
/// makes no background call that could race the scripted request ids
/// (as in `tests/watcher.rs`).
const DOCKER_TEST_METHODS: &[&str] = &[
    "hello",
    "terminal.list",
    "terminal.attach",
    "events.subscribe",
];

async fn timeout<F: std::future::Future>(f: F) -> F::Output {
    tokio::time::timeout(DEADLINE, f)
        .await
        .expect("deadline exceeded")
}

static FIXTURES: OnceLock<TestDir> = OnceLock::new();

extern "C" fn remove_fixtures() {
    if let Some(dir) = FIXTURES.get() {
        dir.cleanup();
    }
}

fn json_line(value: &serde_json::Value) -> String {
    serde_json::to_string(value).unwrap()
}

fn write_script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn write_frames(path: &Path, frames: &[Frame]) {
    let mut bytes = Vec::new();
    for frame in frames {
        bytes.extend_from_slice(&frame.encode());
    }
    std::fs::write(path, bytes).unwrap();
}

fn rpc_reply_frame(id: u64, result: serde_json::Value) -> Frame {
    Frame::data(
        0,
        serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result,
        }))
        .unwrap(),
    )
}

/// POSIX shell helpers that decode framed headers `[channel u32 LE][kind u8][len u32 LE]`
/// and verify actual payload substrings without sleeping or hardcoding JSON lengths.
const FRAME_READER_SH: &str = r#"
read_frame() {
  hdr=$(dd bs=1 count=9 2>/dev/null | od -An -tu1 -v)
  set -- $hdr
  [ $# -eq 9 ] || return 1
  frame_ch=$(($1 + $2 * 256 + $3 * 65536 + $4 * 16777216))
  frame_kind=$5
  frame_len=$(($6 + $7 * 256 + $8 * 65536 + $9 * 16777216))
  if [ "$frame_len" -gt 0 ]; then
    frame_payload=$(dd bs=1 count="$frame_len" 2>/dev/null)
  else
    frame_payload=""
  fi
}
read_ctrl_data() {
  while read_frame; do
    if [ "$frame_ch" = "0" ] && [ "$frame_kind" = "0" ]; then
      return 0
    fi
  done
  return 1
}
read_stream_data() {
  want_ch=$1
  while read_frame; do
    if [ "$frame_ch" = "$want_ch" ] && [ "$frame_kind" = "0" ]; then
      return 0
    fi
  done
  return 1
}
"#;

/// All fake `docker` scripts and frame payloads are created once per process
/// before any test spawns a child, preventing ETXTBSY without sleeps/retries.
fn fixtures() -> &'static Path {
    FIXTURES
        .get_or_init(|| {
        let dir = TestDir::new("hc-tui-client-docker");

        let hello_framed = json_line(&json!({
            "jsonrpc": "2.0",
            "id": 0,
            "result": fakecore::hello_result(DOCKER_TEST_METHODS),
        }));
        let hello_plain = json_line(&json!({
            "jsonrpc": "2.0",
            "id": 0,
            "result": fakecore::hello_result_framed(DOCKER_TEST_METHODS, &[], false),
        }));

        // 1. Framed Client RPC fixture.
        let list_bin = dir.join("list.bin");
        write_frames(
            &list_bin,
            &[rpc_reply_frame(
                1,
                json!({ "terminals": [common::minimal_terminal()], "hidden_finished": 0 }),
            )],
        );
        write_script(
            &dir.join("docker-rpc"),
            &format!(
                "{FRAME_READER_SH}\n\
                 printf '%s\\n' \"$*\" > '{argv}'\n\
                 IFS= read -r hello\n\
                 case \"$hello\" in *'\"method\":\"hello\"'*'\"framed\":true'*) ;; *) exit 91 ;; esac\n\
                 printf '%s\\n' '{hello_framed}'\n\
                 read_ctrl_data || exit 92\n\
                 case \"$frame_payload\" in *'\"id\":1'*'\"method\":\"terminal.list\"'*) ;; *) exit 93 ;; esac\n\
                 cat '{list}'\n\
                 cat >/dev/null",
                argv = dir.join("rpc.argv").display(),
                list = list_bin.display(),
            ),
        );

        // 2. Nonzero exit diagnostic fixture.
        write_script(
            &dir.join("docker-exit"),
            "echo 'Error response from daemon: container dev-box is not running' >&2\nexit 125",
        );

        // 3. Shared AttachConn multiplexing + unexpected failure recovery fixture.
        let term1 = common::minimal_terminal();
        let mut term2 = common::minimal_terminal();
        term2["address"] = json!("t2");
        let mut term3 = common::minimal_terminal();
        term3["address"] = json!("t3");

        let ch1_bin = dir.join("ch1.bin");
        write_frames(
            &ch1_bin,
            &[
                rpc_reply_frame(1, fakecore::attach_result(1, term1, true, false)),
                Frame::data(1, b"pane-1".to_vec()),
            ],
        );
        let ch2_bin = dir.join("ch2.bin");
        write_frames(
            &ch2_bin,
            &[
                rpc_reply_frame(2, fakecore::attach_result(2, term2, true, false)),
                Frame::data(2, b"pane-2".to_vec()),
            ],
        );
        let ch3_bin = dir.join("reconn.bin");
        write_frames(
            &ch3_bin,
            &[
                rpc_reply_frame(1, fakecore::attach_result(3, term3, true, false)),
                Frame::data(3, b"recovered".to_vec()),
            ],
        );
        let echo_ok_bin = dir.join("echo_ok.bin");
        write_frames(&echo_ok_bin, &[Frame::data(3, b"echo:ok".to_vec())]);
        write_script(
            &dir.join("docker-attach"),
            &format!(
                "{FRAME_READER_SH}\n\
                 printf '%s\\n' $$ >> '{spawns}'\n\
                 printf '%s\\n' \"$*\" >> '{attach_argv}'\n\
                 count=$(wc -l < '{spawns}' | tr -d ' ')\n\
                 IFS= read -r hello\n\
                 case \"$hello\" in *'\"method\":\"hello\"'*'\"framed\":true'*) ;; *) exit 91 ;; esac\n\
                 printf '%s\\n' '{hello_framed}'\n\
                 if [ \"$count\" = \"1\" ]; then\n\
                   read_ctrl_data || exit 92\n\
                   case \"$frame_payload\" in *'\"id\":1'*'\"method\":\"terminal.attach\"'*'\"terminal\":\"t7\"'*) ;; *) exit 93 ;; esac\n\
                   cat '{ch1}'\n\
                   read_ctrl_data || exit 94\n\
                   case \"$frame_payload\" in *'\"id\":2'*'\"method\":\"terminal.attach\"'*'\"terminal\":\"t2\"'*) ;; *) exit 95 ;; esac\n\
                   cat '{ch2}'\n\
                   read_stream_data 1 || exit 96\n\
                   [ \"$frame_payload\" = \"ping\" ] || exit 97\n\
                   echo 'docker daemon lost' >&2\n\
                   exit 1\n\
                 else\n\
                   read_ctrl_data || exit 98\n\
                   case \"$frame_payload\" in *'\"id\":1'*'\"method\":\"terminal.attach\"'*'\"terminal\":\"t3\"'*) ;; *) exit 99 ;; esac\n\
                   cat '{ch3}'\n\
                   read_stream_data 3 || exit 100\n\
                   [ \"$frame_payload\" = \"ok\" ] || exit 101\n\
                   cat '{echo_ok}'\n\
                   cat >/dev/null\n\
                 fi",
                spawns = dir.join("attach.spawns").display(),
                attach_argv = dir.join("attach.argv").display(),
                ch1 = ch1_bin.display(),
                ch2 = ch2_bin.display(),
                ch3 = ch3_bin.display(),
                echo_ok = echo_ok_bin.display(),
            ),
        );

        // 4. Plain-mode Subscription fixture.
        let sub_reply = json_line(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": subscribe::snapshot_value(5, vec![common::minimal_terminal()]),
        }));
        let event = json_line(&subscribe::event_line(
            6,
            "terminal_status",
            Some("t1"),
            json!({"status": "done"}),
        ));
        write_script(
            &dir.join("docker-sub"),
            &format!(
                "printf '%s\\n' \"$*\" > '{sub_argv}'\n\
                 IFS= read -r hello\n\
                 case \"$hello\" in *'\"method\":\"hello\"'*) ;; *) exit 91 ;; esac\n\
                 case \"$hello\" in *'\"framed\":true'*) exit 91 ;; esac\n\
                 printf '%s\\n' '{hello_plain}'\n\
                 IFS= read -r sub\n\
                 case \"$sub\" in *'\"id\":1'*'\"method\":\"events.subscribe\"'*) ;; *) exit 92 ;; esac\n\
                 printf '%s\\n' '{sub_reply}'\n\
                 printf '%s\\n' '{event}'\n\
                 cat >/dev/null",
                sub_argv = dir.join("sub.argv").display(),
            ),
        );

        unsafe {
            libc::atexit(remove_fixtures);
        }
        dir
    })
    .path()
}

fn fake(name: &str) -> PathBuf {
    fixtures().join(name)
}

fn docker_ep(target: &str, session: &str) -> Endpoint {
    Endpoint::Docker(endpoint::docker(target, session).unwrap())
}

#[tokio::test]
async fn docker_client_framed_rpc_round_trip() {
    let script = fake("docker-rpc");
    let config = MovingConfig::default();
    let ep = pinned_ep("docker://alice@dev-box", "work", &config);
    config.use_context("prod");
    let client = timeout(Client::connect(&ep, Some(script.as_os_str())))
        .await
        .unwrap();
    let list = timeout(client.terminal_list(ListParams::default()))
        .await
        .unwrap();
    assert_eq!(list.terminals.len(), 1);
    assert_eq!(list.terminals[0].address, "t7");
    assert_eq!(
        std::fs::read_to_string(fixtures().join("rpc.argv"))
            .unwrap()
            .trim(),
        "--context=staging exec -i -u alice dev-box hc connect --session=work"
    );
    timeout(client.close()).await.unwrap();
}

#[tokio::test]
async fn docker_client_hello_eof_reports_docker_exit_diagnostics() {
    let script = fake("docker-exit");
    let ep = docker_ep("docker://dev-box", "default");
    let err = timeout(Client::connect(&ep, Some(script.as_os_str())))
        .await
        .unwrap_err();
    let ClientError::Transport(transport::Error::Exit {
        kind,
        target,
        status,
        stderr_tail,
    }) = err
    else {
        panic!("expected docker Exit error, got {err:?}");
    };
    assert_eq!(kind, transport::ExitKind::DockerExec);
    assert_eq!(target, "dev-box");
    assert_eq!(status.code(), Some(125));
    assert!(stderr_tail.contains("container dev-box is not running"));
}

#[tokio::test]
async fn docker_attach_conn_multiplexes_and_recovers_from_transport_failure() {
    let script = fake("docker-attach");
    let config = MovingConfig::default();
    let ep = pinned_ep("docker://dev-box", "work", &config);
    let conn = AttachConn::new(ep, Some(script.into_os_string()));

    let a1 = timeout(conn.attach(&params())).await.unwrap();
    let mut p2 = observer();
    p2.terminal = "t2".into();
    let a2 = timeout(conn.attach(&p2)).await.unwrap();
    assert_eq!(a1.channel(), 1);
    assert_eq!(a2.channel(), 2);
    let spawns = fixtures().join("attach.spawns");
    assert_eq!(
        std::fs::read_to_string(&spawns).unwrap().lines().count(),
        1,
        "two attaches must reuse one docker exec child"
    );
    assert_eq!(
        timeout(a1.recv()).await,
        Some(Output::Data(b"pane-1".to_vec()))
    );
    assert_eq!(
        timeout(a2.recv()).await,
        Some(Output::Data(b"pane-2".to_vec()))
    );

    // Trigger an unexpected docker exec failure while both live handles are in use.
    a1.send_input(b"ping").await.unwrap();
    assert_eq!(
        timeout(a1.recv()).await,
        Some(Output::Failed("the wire ended".into()))
    );
    assert_eq!(
        timeout(a2.recv()).await,
        Some(Output::Failed("the wire ended".into()))
    );

    // `docker context use prod` elsewhere must not redirect the reconnect.
    config.use_context("prod");

    // Reconnect while/after the old handles failed spawns a fresh docker exec child
    // and resumes full bidirectional stream operation.
    let mut p3 = params();
    p3.terminal = "t3".into();
    let a3 = timeout(conn.attach(&p3)).await.unwrap();
    assert_eq!(a3.channel(), 3);
    assert_eq!(
        std::fs::read_to_string(&spawns).unwrap().lines().count(),
        2,
        "recovery attach must spawn a fresh docker exec child"
    );
    let argvs = std::fs::read_to_string(fixtures().join("attach.argv")).unwrap();
    assert_eq!(
        argvs.lines().collect::<Vec<_>>(),
        vec!["--context=staging exec -i dev-box hc connect --session=work"; 2],
        "both the first connection and the recovery pin the original context"
    );
    assert_eq!(
        timeout(a3.recv()).await,
        Some(Output::Data(b"recovered".to_vec()))
    );
    a3.send_input(b"ok").await.unwrap();
    assert_eq!(
        timeout(a3.recv()).await,
        Some(Output::Data(b"echo:ok".to_vec()))
    );
}

#[tokio::test]
async fn docker_subscription_delivers_snapshot_and_events_in_plain_mode() {
    let script = fake("docker-sub");
    let config = MovingConfig::default();
    let ep = pinned_ep("docker://1000:1000@dev-box", "default", &config);
    config.use_context("prod");
    let mut sub = timeout(Subscription::connect(
        &ep,
        Some(script.as_os_str()),
        &subscribe::params(),
    ))
    .await
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(fixtures().join("sub.argv"))
            .unwrap()
            .trim(),
        "--context=staging exec -i -u 1000:1000 dev-box hc connect --session=default"
    );
    assert_eq!(sub.snapshot().seq, 5);
    assert_eq!(sub.snapshot().terminals.len(), 1);
    let ServerNotification::Event(ev) = subscribe::recv(&mut sub).await else {
        panic!("expected Event notification");
    };
    assert_eq!(ev.seq, 6);
    assert_eq!(ev.terminal.as_deref(), Some("t1"));
    timeout(sub.close()).await.unwrap();
}
