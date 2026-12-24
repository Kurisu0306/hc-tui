//! The shared fake core of the branch probe tests: the served answers,
//! the recorded `machine.exec` requests and the sidebar read-backs.
use super::*;
use crate::sidebar::fixture::machine;
use crate::testcore::{self, FakeCore};
use hc_proto::frame::{Frame, Kind};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::mpsc;

/// The hello every probe test advertises, `machine.exec` included.
pub(super) const METHODS: &[&str] = &["machine.exec", "doc.get", "machine.list", "terminal.list"];

pub(super) type Answers = Arc<dyn Fn(&Value) -> Result<Value, Value> + Send + Sync>;

/// Serves every conn the app opens: fixed answers for the watcher-ish
/// reads, `answers` for the rest (`Err` goes out as a JSON-RPC error).
/// Every request lands on `requests`, recorded before it is answered.
pub(super) fn serve(
    mut rpc_rx: mpsc::Receiver<FakeCore>,
    requests: mpsc::Sender<Value>,
    methods: &'static [&'static str],
    answers: Answers,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(mut core) = rpc_rx.recv().await {
            let requests = requests.clone();
            let answers = answers.clone();
            tokio::spawn(async move {
                let _ = requests.send(json!({"method": CONNECT})).await;
                core.read_hello().await;
                core.answer_hello(true, methods, &[]).await;
                while let Some(frame) = core.try_read_frame().await {
                    if frame.channel != 0 || frame.kind != Kind::Data {
                        continue;
                    }
                    let req: Value = serde_json::from_slice(&frame.payload).unwrap();
                    let _ = requests
                        .send(json!({"method": req["method"], "params": req["params"]}))
                        .await;
                    let reply = match req["method"].as_str() {
                        Some("doc.get") => Ok(json!({"value": null, "version": 1})),
                        Some("machine.list") => Ok(json!({"machines": []})),
                        Some("terminal.list") => Ok(json!({"terminals": []})),
                        _ => answers(&req),
                    };
                    if reply == hang() {
                        continue;
                    }
                    let message = match reply {
                        Ok(result) => json!({"jsonrpc": "2.0", "id": req["id"], "result": result}),
                        Err(error) => json!({"jsonrpc": "2.0", "id": req["id"], "error": error}),
                    };
                    let payload = serde_json::to_vec(&message).unwrap();
                    core.send(&Frame::data(0, payload).encode()).await;
                }
            });
        }
    })
}

/// A finished `machine.exec`: code, `timed_out`, stdout and stderr,
/// base64 the way the wire sends them.
pub(super) fn ran(code: i64, timed_out: bool, stdout: &str, stderr: &str) -> Result<Value, Value> {
    Ok(json!({
        "code": code, "signal": null,
        "stdout": crate::selection::base64_encode(stdout.as_bytes()),
        "stderr": crate::selection::base64_encode(stderr.as_bytes()),
        "truncated": false, "timed_out": timed_out, "ms": 1,
    }))
}

/// The home folder in the home-rule tests.
pub(super) const HOME: &str = "/home/user";

/// Recorded on `requests` for every connection the app opens.
pub(super) const CONNECT: &str = "<connect>";

/// A request the fake core reads and never answers (a hung machine).
pub(super) fn hang() -> Result<Value, Value> {
    Err(json!({"hang": true}))
}

/// A JSON-RPC error of `kind`, the way `hc` sends one.
pub(super) fn rpc_error(code: i64, kind: &str) -> Result<Value, Value> {
    Err(json!({"code": code, "message": kind, "data": {"kind": kind}}))
}

pub(super) fn denied() -> Result<Value, Value> {
    rpc_error(-32000, "denied")
}

/// Publishes `terms` (plus `features` on the core's hello) and runs the
/// reconcile path a watcher publish takes.
pub(super) fn publish(app: &mut App, terms: Vec<hc_proto::terminal::Terminal>, features: &[&str]) {
    app.view = crate::sidebar::fixture::view(terms, vec![machine("host-a", "connected")]);
    app.view.features = features.iter().map(|f| (*f).to_owned()).collect();
    app.reconcile_published_view();
}

/// The next answer the worker sends back, applied like the runtime does.
pub(super) async fn next_reply(app: &mut App) -> crate::app::branch_probe::Reply {
    let reply = tokio::time::timeout(testcore::DEADLINE, app.branch.rx.recv())
        .await
        .expect("probe never answered")
        .expect("probe worker stopped");
    app.on_branch_reply(reply.clone());
    reply
}

/// Every `machine.exec` recorded so far, each checked to be one of the
/// probe's two commands: the branch probe never sends anything but git.
pub(super) fn all_execs(recorded: &mut mpsc::Receiver<Value>) -> Vec<Value> {
    let execs: Vec<Value> = std::iter::from_fn(|| recorded.try_recv().ok())
        .filter(|req| req["method"] == "machine.exec")
        .map(|req| req["params"].clone())
        .collect();
    for exec in &execs {
        let argv = exec["argv"].as_array().expect("argv");
        let cwd = argv[2].as_str().expect("cwd");
        let known = [
            json!(crate::workspace_branch::argv(cwd)),
            json!(crate::workspace_branch::ahead_behind_argv(cwd)),
        ];
        assert!(known.contains(&exec["argv"]), "{exec}");
    }
    execs
}

/// The recorded `rev-parse` execs, one per asked folder; the ahead/behind
/// `rev-list` that follows a branch is left to `all_execs`.
pub(super) fn execs(recorded: &mut mpsc::Receiver<Value>) -> Vec<Value> {
    all_execs(recorded)
        .into_iter()
        .filter(|exec| exec["argv"][3] == "rev-parse")
        .collect()
}

pub(super) fn local_branch(app: &App) -> Option<String> {
    app.projection.snapshot.workspaces[0].branch.clone()
}

/// The local workspace row's context menu labels, as a right-click opens it.
pub(super) fn workspace_menu(app: &mut App) -> Vec<&'static str> {
    draw_to(app, 120, 40);
    let hit = app
        .hit_map
        .workspaces
        .iter()
        .find(|h| h.endpoint_id == ClientEndpointId::Local)
        .expect("a local workspace row")
        .clone();
    app.context_menu_press((hit.rect.x, hit.rect.y));
    let menu = app.menu.take().expect("the workspace row opens a menu");
    menu.items().iter().map(|item| item.label).collect()
}
