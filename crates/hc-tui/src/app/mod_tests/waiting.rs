//! The Waiting overlay end to end: eligibility, the lazy probe worker,
//! one `machine.exec` listing per machine, the Claude `file.read`
//! layer, and the presentation-only overlay on a shown Idle.
use super::*;
use crate::chrome::status::AgentStatus;
use crate::testcore::{self, FakeCore};
use hc_proto::client::Client;
use hc_proto::frame::Kind;
use hc_proto::terminal::{Foreground, Status};
use hc_proto::watch::OpenRpc;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::mpsc;

/// A live agent carrying `word`/`app` on its root record, a foreground
/// pid and the space/tab labels the projection needs.
pub(super) fn waiting_agent(
    address: &str,
    word: &str,
    app: &str,
    pid: i32,
) -> hc_proto::terminal::Terminal {
    let mut term = crate::sidebar::fixture::agent(address, word);
    term.status = Some(Status {
        state: word.into(),
        app: app.into(),
        ..Status::default()
    });
    term.foreground = Some(Foreground {
        pid,
        name: app.into(),
        argv: vec![app.into()],
        cwd: "/home/user/proj".into(),
    });
    term.labels.insert("herdr.space".into(), "space-a".into());
    term.labels.insert("herdr.tab".into(), "tab-a".into());
    term
}

/// The app plus `rpc_rx`, which hands out the server half of every
/// conn `set_operations` opens for its workers. The watcher rides its
/// own opener — its `machine.list`/`doc.get` polling is not the probe
/// worker, and must not count against the worker's laziness.
pub(super) fn waiting_app() -> (App, mpsc::Receiver<FakeCore>) {
    let (rpc_accepted, rpc_rx) = mpsc::channel(8);
    let rpc: OpenRpc = hc_proto::client::shared_rpc_with(move || {
        let tx = rpc_accepted.clone();
        async move {
            let (core, read, write) = testcore::pair(64 * 1024);
            if tx.send(core).await.is_err() {
                return Err(hc_proto::client::Error::Timeout("fake accept"));
            }
            Client::open(read, write, None).await
        }
    });
    let (sub_accepted, _sub_rx) = mpsc::channel(4);
    let (watcher_rpc, sub) = testcore::openers(sub_accepted);
    let watcher = Watcher::with_openers(
        watcher_rpc,
        sub,
        hc_proto::watch::WatchParams {
            traversal: Some(crate::project::agent_traversal),
            ..hc_proto::watch::WatchParams::default()
        },
    );
    let open: OpenAttach = Arc::new(|_| Box::pin(std::future::pending()));
    let config = crate::config::Config::default();
    let live = config.live_keybinds();
    let shell = crate::chrome::ClientShellConfig::from_config(
        &config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    let mut app = App::new(watcher, open, live, shell, Arc::new(Probe::default()));
    app.set_operations(rpc);
    (app, rpc_rx)
}

/// Answers every conn `rpc_rx` hands out: `methods` is the hello
/// advertisement, `answers` supplies results beyond the fixed
/// `doc.get`/`machine.list`/`terminal.list`, and every request's
/// `method`+`params` lands on `requests` for assertions.
pub(super) fn serve_all(
    mut rpc_rx: mpsc::Receiver<FakeCore>,
    requests: mpsc::Sender<Value>,
    methods: &'static [&'static str],
    answers: Arc<dyn Fn(&Value) -> Value + Send + Sync>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(core) = rpc_rx.recv().await {
            let requests = requests.clone();
            let answers = answers.clone();
            tokio::spawn(async move {
                let mut core = core;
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
                    let result = match req["method"].as_str() {
                        Some("doc.get") => json!({"value": null, "version": 1}),
                        Some("machine.list") => json!({"machines": []}),
                        Some("terminal.list") => json!({"terminals": []}),
                        _ => answers(&req),
                    };
                    core.reply(&req["id"], result).await;
                }
            });
        }
    })
}

/// Publishes `terms` as the current view and reconciles —
/// `sync_waiting` runs inside.
pub(super) fn publish(app: &mut App, terms: Vec<hc_proto::terminal::Terminal>) {
    app.view = crate::sidebar::fixture::view(terms, vec![]);
    app.reconcile_published_view();
}

/// The next probe outcome, with the test deadline wrapped around it.
pub(super) async fn waiting_result(app: &mut App) -> crate::app::waiting::Outcome {
    tokio::time::timeout(testcore::DEADLINE, app.waiting_rx.recv())
        .await
        .expect("probe never resolved")
        .expect("probe worker stopped")
}

pub(super) fn agent_status_of(app: &App, pane_id: &str) -> crate::chrome::status::AgentStatus {
    app.projection
        .snapshot
        .agents
        .iter()
        .find(|agent| agent.pane_id == pane_id)
        .map(|agent| agent.agent_status)
        .expect("agent not projected")
}

/// A `machine.exec` result carrying `stdout` text, base64 the way the
/// wire sends it.
pub(super) fn exec_result(stdout: &str) -> Value {
    json!({
        "code": 0, "signal": null,
        "stdout": crate::selection::base64_encode(stdout.as_bytes()),
        "stderr": "", "truncated": false, "timed_out": false, "ms": 1,
    })
}

/// A `ps` listing with the agent row plus optional extra rows.
pub(super) fn ps(agent_pid: u32, agent_etime: &str, extra: &str) -> String {
    format!("{agent_pid:>6}       1    {agent_etime} devin\n{extra}")
}

/// A Waiting process listing — the workspace branch probe shares the
/// conn and its `git` execs are not counted here.
pub(super) fn is_listing(req: &Value) -> bool {
    req["method"] == "machine.exec" && req["params"]["argv"][0] == "ps"
}

pub(super) const METHODS: &[&str] = &[
    "machine.exec",
    "file.read",
    "doc.get",
    "machine.list",
    "terminal.list",
];

#[tokio::test]
async fn an_idle_agent_with_a_tool_shell_descendant_shows_waiting() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, _recorded) = mpsc::channel(64);
    let answers = Arc::new(|req: &Value| {
        assert_eq!(req["method"], "machine.exec");
        exec_result(&ps(
            4242,
            "08:20",
            "  4300    4242       07:00 zsh -c sleep 30\n",
        ))
    });
    let serve = serve_all(rpc_rx, requests, METHODS, answers);
    publish(&mut app, vec![waiting_agent("t1", "idle", "devin", 4242)]);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Idle);

    // The shell must show in two consecutive listings — the first is
    // only a candidate, the second is the evidence.
    let outcome = waiting_result(&mut app).await;
    assert!(outcome.candidate && !outcome.waiting);
    app.on_waiting_result(outcome);
    let probed = app.waiting["t1"].probed_at;
    app.tick_waiting(probed + std::time::Duration::from_secs(3));
    let outcome = waiting_result(&mut app).await;
    assert!(outcome.waiting);
    app.on_waiting_result(outcome);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
    serve.abort();
}

#[tokio::test]
async fn no_eligible_terminal_opens_no_connection() {
    let (mut app, mut rpc_rx) = waiting_app();
    // A live view with no eligible terminal: the worker must not even
    // open the shared conn for a cycle. The plain shell has no folder, so the
    // branch probe stays quiet too.
    let mut shell = crate::sidebar::fixture::term("t1");
    shell.cwd.clear();
    publish(&mut app, vec![shell]);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(
        rpc_rx.try_recv().is_err(),
        "a conn opened with no eligible terminal"
    );
}

#[tokio::test]
async fn one_listing_serves_every_agent_on_a_machine() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let answers = Arc::new(|_req: &Value| {
        exec_result(
            "  4242       1       08:20 devin\n\
              4300    4242       07:00 zsh -c sleep 30\n\
              5200       1       08:30 devin\n\
              5300    5200       07:10 sh -c sleep 10\n",
        )
    });
    let serve = serve_all(rpc_rx, requests, METHODS, answers);
    publish(
        &mut app,
        vec![
            waiting_agent("t1", "idle", "devin", 4242),
            waiting_agent("t2", "idle", "devin", 5200),
        ],
    );
    // First listing: both shells are candidates; the second listing
    // confirms them — still one `ps` per machine per cycle.
    let first = waiting_result(&mut app).await;
    let second = waiting_result(&mut app).await;
    app.on_waiting_result(first);
    app.on_waiting_result(second);
    let probed = app.waiting["t1"].probed_at;
    app.tick_waiting(probed + std::time::Duration::from_secs(3));
    let first = waiting_result(&mut app).await;
    let second = waiting_result(&mut app).await;
    app.on_waiting_result(first);
    app.on_waiting_result(second);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
    assert_eq!(agent_status_of(&app, "t2"), AgentStatus::Waiting);
    // Two cycles, one listing each — the terminals always shared it.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let mut execs = 0;
    while let Ok(req) = recorded.try_recv() {
        if is_listing(&req) {
            execs += 1;
        }
    }
    assert_eq!(execs, 2, "each terminal ran its own listing");
    serve.abort();
}

#[tokio::test]
async fn a_transient_shell_needs_two_consecutive_listings() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, _recorded) = mpsc::channel(64);
    // The listing's shell pid changes between cycles — a `sh -c`
    // helper that lives only milliseconds (a statusLine or hook) must
    // not flicker the row idle → waiting → idle.
    let extra = Arc::new(std::sync::Mutex::new(String::from(
        "  4300    4242       07:00 sh -c sleep 30\n",
    )));
    let served = extra.clone();
    let answers = Arc::new(move |_req: &Value| {
        let extra = served.lock().unwrap().clone();
        exec_result(&format!("  4242       1       08:20 devin\n{extra}"))
    });
    let serve = serve_all(rpc_rx, requests, METHODS, answers);
    publish(&mut app, vec![waiting_agent("t1", "idle", "devin", 4242)]);

    // First sighting of pid 4300: a candidate, not yet evidence.
    let first = waiting_result(&mut app).await;
    assert!(first.candidate && !first.waiting);
    app.on_waiting_result(first);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Idle);

    // The same pid in the next listing is the evidence.
    let probed = app.waiting["t1"].probed_at;
    app.tick_waiting(probed + std::time::Duration::from_secs(3));
    let second = waiting_result(&mut app).await;
    assert!(second.waiting);
    app.on_waiting_result(second);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);

    // A different pid is a different shell — the count starts over.
    *extra.lock().unwrap() = "  4400    4242       07:10 sh -c sleep 30\n".into();
    let probed = app.waiting["t1"].probed_at;
    app.tick_waiting(probed + std::time::Duration::from_secs(3));
    let third = waiting_result(&mut app).await;
    assert!(third.candidate && !third.waiting);
    app.on_waiting_result(third);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Idle);
    serve.abort();
}

#[tokio::test]
async fn out_of_phase_terminals_keep_their_first_sighting() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, _recorded) = mpsc::channel(64);
    let answers = Arc::new(|_req: &Value| {
        exec_result(
            "  4242       1       08:20 devin\n\
                 4300    4242       07:00 sh -c sleep 30\n\
                 5200       1       08:30 devin\n\
                 5300    5200       07:10 sh -c sleep 10\n",
        )
    });
    let serve = serve_all(rpc_rx, requests, METHODS, answers);
    publish(&mut app, vec![waiting_agent("t1", "idle", "devin", 4242)]);
    // A's first listing: a sighting, not yet evidence.
    let first = waiting_result(&mut app).await;
    assert!(first.candidate && !first.waiting);
    app.on_waiting_result(first);

    // B becomes eligible mid-phase: its own cycle must not erase A's
    // sighting — the interleaved case, not an edge case.
    publish(
        &mut app,
        vec![
            waiting_agent("t1", "idle", "devin", 4242),
            waiting_agent("t2", "idle", "devin", 5200),
        ],
    );
    let second = waiting_result(&mut app).await;
    assert_eq!(second.address, "t2");
    assert!(second.candidate && !second.waiting);
    app.on_waiting_result(second);

    // A's second own listing reaches Waiting on the kept sighting.
    let probed = app.waiting["t1"].probed_at;
    app.tick_waiting(probed + std::time::Duration::from_secs(3));
    let third = waiting_result(&mut app).await;
    assert_eq!(third.address, "t1");
    assert!(third.waiting, "A's sighting was erased by B's cycle");
    app.on_waiting_result(third);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);

    // B's second own listing reaches Waiting on its kept sighting.
    let probed = app.waiting["t2"].probed_at;
    app.tick_waiting(probed + std::time::Duration::from_secs(3));
    let fourth = waiting_result(&mut app).await;
    assert!(fourth.waiting, "B's sighting was erased by A's cycle");
    app.on_waiting_result(fourth);
    assert_eq!(agent_status_of(&app, "t2"), AgentStatus::Waiting);
    serve.abort();
}
