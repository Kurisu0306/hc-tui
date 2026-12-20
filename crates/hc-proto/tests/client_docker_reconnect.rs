//! Reconnect paths over a pinned Docker context: the shared RPC opener and
//! the watcher's subscription opener (the two owners that rebuild their
//! connection on their own) each reconnect after the wire dies, and the
//! second `docker` child still gets the context pinned at startup.
#![cfg(unix)]

mod common;

use common::docker_pin::{MovingConfig, pinned_ep};
use common::scratch::TestDir;
use common::{fakecore, subscribe};
use hc_proto::client::shared_rpc;
use hc_proto::watch::{SubAttempt, subscription_opener};
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

const METHODS: &[&str] = &["hello", "terminal.list", "events.subscribe"];
const DEADLINE: Duration = Duration::from_secs(15);

static FIXTURES: OnceLock<TestDir> = OnceLock::new();

extern "C" fn remove_fixtures() {
    if let Some(dir) = FIXTURES.get() {
        dir.cleanup();
    }
}

fn line(value: &serde_json::Value) -> String {
    serde_json::to_string(value).unwrap()
}

/// Two fake `docker` scripts. Each records its arguments, answers the
/// handshake and exits, so the wire dies right after connecting.
fn fixtures() -> &'static Path {
    FIXTURES
        .get_or_init(|| {
            let dir = TestDir::new("hc-tui-docker-reconnect");
            let hello_framed = line(&json!({
                "jsonrpc": "2.0", "id": 0,
                "result": fakecore::hello_result(METHODS),
            }));
            let hello_plain = line(&json!({
                "jsonrpc": "2.0", "id": 0,
                "result": fakecore::hello_result_framed(METHODS, &[], false),
            }));
            let sub_reply = line(&json!({
                "jsonrpc": "2.0", "id": 1,
                "result": subscribe::snapshot_value(5, vec![common::minimal_terminal()]),
            }));
            let scripts = [
                (
                    "docker-rpc",
                    format!(
                        "printf '%s\\n' \"$*\" >> '{argv}'\nIFS= read -r hello\nprintf '%s\\n' '{hello_framed}'\nexit 0\n",
                        argv = dir.join("rpc.argv").display(),
                    ),
                ),
                (
                    "docker-sub",
                    format!(
                        "printf '%s\\n' \"$*\" >> '{argv}'\nIFS= read -r hello\nprintf '%s\\n' '{hello_plain}'\nIFS= read -r sub\nprintf '%s\\n' '{sub_reply}'\nexit 0\n",
                        argv = dir.join("sub.argv").display(),
                    ),
                ),
            ];
            for (name, body) in scripts {
                let path = dir.join(name);
                std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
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

fn recorded(name: &str) -> Vec<String> {
    std::fs::read_to_string(fixtures().join(name))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn shared_rpc_reconnects_with_the_pinned_context() {
    let config = MovingConfig::default();
    let ep = pinned_ep("docker://dev-box", "work", &config);
    let rpc = shared_rpc(ep, Some(fake("docker-rpc").into_os_string()));

    let first = tokio::time::timeout(DEADLINE, rpc())
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(DEADLINE, async {
        while !first.is_closed() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the first wire never died");

    // `docker context use prod` elsewhere, then the owner rebuilds its wire.
    config.use_context("prod");
    let second = tokio::time::timeout(DEADLINE, rpc())
        .await
        .unwrap()
        .unwrap();
    drop(second);

    assert_eq!(
        recorded("rpc.argv"),
        vec!["--context=staging exec -i dev-box hc connect --session=work"; 2]
    );
}

#[tokio::test]
async fn subscription_reconnects_with_the_pinned_context() {
    let config = MovingConfig::default();
    let ep = pinned_ep("docker://dev-box", "work", &config);
    let sub = subscription_opener(
        &ep,
        Some(fake("docker-sub").as_os_str()),
        Default::default(),
    );

    for attempt in 0..2 {
        let SubAttempt::Subscribed(subscription) =
            tokio::time::timeout(DEADLINE, sub(subscribe::params()))
                .await
                .unwrap()
        else {
            panic!("attempt {attempt}: expected a live subscription");
        };
        // The wire dies; the watcher's actor would now open another attempt.
        drop(subscription);
        config.use_context("prod");
    }

    assert_eq!(
        recorded("sub.argv"),
        vec!["--context=staging exec -i dev-box hc connect --session=work"; 2]
    );
}
