//! An empty core gets one default workspace while a client is attached
//! (herdr 0.9.5's `ensure_default_workspace`), however many clients watch it.
use super::endpoint_nav::{app_multi, pending_attach, spaced_term};
use super::*;
use crate::sidebar::fixture::machine;
use crate::testcore::{self, FakeCore};
use hc_proto::watch::Link;
use serde_json::{Value, json};
use std::sync::Mutex;
use tokio::sync::Semaphore;

/// What the clients of one core share: the layout document and the
/// terminals. `runs` permits bound how many `terminal.run` calls answer.
struct Shared {
    document: Value,
    version: u64,
    terminals: Vec<Value>,
    asked: usize,
    fail: Option<Fail>,
}

#[derive(Clone, Copy, PartialEq)]
enum Fail {
    /// The core answers this method with an error.
    Refuse(&'static str),
    /// The connection ends before `terminal.run` is answered.
    HangUp,
}

#[derive(Clone)]
struct Core {
    shared: Arc<Mutex<Shared>>,
    runs: Arc<Semaphore>,
}

impl Core {
    fn new() -> Self {
        Self {
            shared: Arc::new(Mutex::new(Shared {
                document: Value::Null,
                version: 0,
                terminals: Vec::new(),
                asked: 0,
                fail: None,
            })),
            runs: Arc::new(Semaphore::new(Semaphore::MAX_PERMITS)),
        }
    }

    fn asked(&self) -> usize {
        self.shared.lock().unwrap().asked
    }

    fn document(&self) -> Value {
        self.shared.lock().unwrap().document.clone()
    }

    /// `Ok(result)` or `Err(kind)` for one request.
    fn answer(&self, request: &Value) -> Result<Value, &'static str> {
        let mut shared = self.shared.lock().unwrap();
        let params = &request["params"];
        match request["method"].as_str().unwrap() {
            method if matches!(shared.fail, Some(Fail::Refuse(refused)) if refused == method) => {
                Err("refused")
            }
            "doc.get" if params["name"] == "hc-tui" => {
                Ok(json!({"value": shared.document, "version": shared.version}))
            }
            "doc.get" => Ok(json!({"value": null, "version": 0})),
            "doc.set" if params["version"] == shared.version => {
                shared.document = params["value"].clone();
                shared.version += 1;
                Ok(json!({"version": shared.version}))
            }
            "doc.set" => Err("conflict"),
            "terminal.list" => {
                Ok(json!({"terminals": shared.terminals, "hidden_finished": 0, "machines": []}))
            }
            "terminal.run" => {
                let mut terminal = testcore::minimal_terminal();
                terminal["address"] = json!(format!("t{}", shared.asked));
                terminal["created_ms"] = json!(shared.asked);
                terminal["labels"] = params["labels"].clone();
                terminal["cwd"] = json!("/home/user/acme-shop");
                shared.terminals.push(terminal.clone());
                Ok(terminal)
            }
            _ => Ok(Value::Null),
        }
    }

    async fn serve(self, mut wire: FakeCore) {
        wire.read_hello().await;
        let methods = ["doc.get", "doc.set", "terminal.list", "terminal.run"];
        wire.answer_hello(true, &methods, &[]).await;
        while let Some(frame) = wire.try_read_frame().await {
            let request: Value = serde_json::from_slice(&frame.payload).unwrap();
            if request["method"] == "terminal.run" {
                self.shared.lock().unwrap().asked += 1;
                self.runs.acquire().await.unwrap().forget();
                if self.shared.lock().unwrap().fail == Some(Fail::HangUp) {
                    return;
                }
            }
            let id = &request["id"];
            let reply = match self.answer(&request) {
                Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                Err(kind) => json!({"jsonrpc": "2.0", "id": id, "error":
                    {"code": -32000, "message": kind, "data": {"kind": kind}}}),
            };
            let payload = serde_json::to_vec(&reply).unwrap();
            wire.send(&hc_proto::frame::Frame::data(0, payload).encode())
                .await;
        }
    }

    /// A client of this core that has not published a view yet.
    fn client(&self, terms: Vec<hc_proto::terminal::Terminal>) -> App {
        self.attach(app_with_terms(terms))
    }

    fn attach(&self, mut app: App) -> App {
        pending_attach(&mut app);
        let (accepted, mut wires) = mpsc::channel(4);
        let (rpc, _sub) = testcore::openers(accepted);
        let core = self.clone();
        tokio::spawn(async move {
            while let Some(wire) = wires.recv().await {
                tokio::spawn(core.clone().serve(wire));
            }
        });
        app.set_operations(rpc);
        app.view.core.as_mut().unwrap().id = "core-fake-1".into();
        app
    }

    /// Publish the core's present terminals to `app`.
    fn publish(&self, app: &mut App) {
        let terminals = self.shared.lock().unwrap().terminals.clone();
        let terminals = terminals
            .into_iter()
            .map(|t| serde_json::from_value(t).unwrap())
            .collect();
        publish(app, terminals);
    }

    async fn until_asked(&self, count: usize) {
        tokio::time::timeout(testcore::DEADLINE, async {
            while self.asked() < count {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("terminal.run never came");
    }
}

fn publish(app: &mut App, terminals: Vec<hc_proto::terminal::Terminal>) {
    let seq = app.view.inventory.seq() + 1;
    app.view.inventory_mut().replace(seq, terminals);
    app.reconcile_published_view();
}

async fn settle(app: &mut App) {
    let result = tokio::time::timeout(
        testcore::DEADLINE,
        App::operation_result(&mut app.operations),
    )
    .await
    .expect("no action was running");
    app.on_operation(result);
}

/// Let the minimum life of the last default workspace pass.
fn age(app: &mut App) {
    let past = Instant::now() - std::time::Duration::from_secs(60);
    app.default_workspace.requested = Some(past);
}

fn shown(app: &mut App) -> String {
    screen_lines(&draw_to(app, 100, 24)).join("\n")
}

#[tokio::test]
async fn an_empty_core_shows_a_workspace_without_a_key() {
    let core = Core::new();
    let mut app = core.client(vec![]);
    app.shell.prompt_new_workspace_name = true;
    core.publish(&mut app);
    settle(&mut app).await;
    // The result can precede the inventory event: that is not empty again.
    core.publish(&mut app);
    core.publish(&mut app);

    assert_eq!(app.focused.as_deref(), Some("t1"));
    assert!(app.dialog.is_none() && app.notice.is_none());
    let screen = shown(&mut app);
    assert!(screen.contains("acme-shop"), "{screen}");
    assert_eq!((core.asked(), app.pending_actions), (1, 0));
    // The claim is gone with the creation it guarded.
    assert_eq!(core.document()["default_workspace"], Value::Null);
}

#[tokio::test]
async fn losing_the_last_workspace_brings_a_new_one_each_time() {
    let core = Core::new();
    let mut app = core.client(vec![spaced_term("t9", "work")]);
    app.reconcile_published_view();
    assert_eq!(app.pending_actions, 0);

    for count in 1..=2 {
        core.shared.lock().unwrap().terminals.clear();
        age(&mut app);
        core.publish(&mut app);
        settle(&mut app).await;
        core.publish(&mut app);
        assert_eq!(core.asked(), count);
        assert_eq!(app.focused, Some(format!("t{count}")));
    }
}

#[tokio::test]
async fn two_clients_seeing_the_core_empty_create_one_workspace() {
    let core = Core::new();
    let (mut first, mut second) = (core.client(vec![]), core.client(vec![]));
    let held = core.runs.forget_permits(Semaphore::MAX_PERMITS);
    core.publish(&mut first);
    core.until_asked(1).await;
    // The first creation is still running and no terminal is listed yet.
    core.publish(&mut second);
    settle(&mut second).await;
    core.runs.add_permits(held);
    settle(&mut first).await;

    for app in [&mut first, &mut second] {
        core.publish(app);
        assert_eq!(app.focused.as_deref(), Some("t1"));
        assert!(app.notice.is_none());
        assert_eq!(app.pending_actions, 0);
    }
    assert_eq!(core.asked(), 1);
}

#[tokio::test]
async fn a_client_behind_the_other_ones_creation_stands_down() {
    let core = Core::new();
    let (mut first, mut late) = (core.client(vec![]), core.client(vec![]));
    core.publish(&mut first);
    settle(&mut first).await;
    // `late` still sees the inventory from before that creation.
    publish(&mut late, vec![]);
    settle(&mut late).await;
    assert_eq!(core.asked(), 1);
    // Its claim must not block the next time the core is empty.
    assert_eq!(core.document()["default_workspace"], Value::Null);
}

#[tokio::test]
async fn a_claim_left_by_a_client_that_died_expires() {
    let core = Core::new();
    core.shared.lock().unwrap().document =
        json!({"schema": 1, "default_workspace": {"space": "gone", "at_ms": 1}});
    let mut app = core.client(vec![]);
    core.publish(&mut app);
    settle(&mut app).await;
    assert_eq!(core.asked(), 1);
}

#[tokio::test]
async fn a_failed_creation_is_reported_once_and_not_repeated() {
    let core = Core::new();
    core.shared.lock().unwrap().fail = Some(Fail::Refuse("terminal.run"));
    let mut app = core.client(vec![]);
    core.publish(&mut app);
    settle(&mut app).await;
    assert!(app.notice.is_some());
    age(&mut app);
    for _ in 0..3 {
        core.publish(&mut app);
        assert_eq!(app.pending_actions, 0);
    }
    assert_eq!(core.asked(), 1);
}

#[tokio::test]
async fn a_failed_creation_lets_another_client_create_at_once() {
    for method in ["terminal.list", "terminal.run"] {
        let core = Core::new();
        core.shared.lock().unwrap().fail = Some(Fail::Refuse(method));
        let (mut first, mut second) = (core.client(vec![]), core.client(vec![]));
        core.publish(&mut first);
        settle(&mut first).await;
        assert!(first.notice.is_some(), "{method}");
        assert_eq!(
            core.document()["default_workspace"],
            Value::Null,
            "{method}"
        );

        core.shared.lock().unwrap().fail = None;
        core.publish(&mut second);
        settle(&mut second).await;
        core.publish(&mut second);
        assert!(second.focused.is_some(), "{method}");
    }
}

#[tokio::test]
async fn a_creation_with_an_unknown_outcome_keeps_its_claim() {
    let core = Core::new();
    core.shared.lock().unwrap().fail = Some(Fail::HangUp);
    let (mut first, mut second) = (core.client(vec![]), core.client(vec![]));
    core.publish(&mut first);
    settle(&mut first).await;
    assert!(first.notice.is_some());

    // The shell may still appear: a second one now could be one too many.
    core.shared.lock().unwrap().fail = None;
    core.publish(&mut second);
    settle(&mut second).await;
    assert_eq!(core.asked(), 1);
}

#[tokio::test]
async fn a_core_without_machine_list_gets_a_workspace() {
    let core = Core::new();
    let mut app = core.client(vec![]);
    app.view.machines = None;
    // The first fetch failed, which says nothing about the machines.
    app.view
        .notes
        .insert("machine.list".into(), "timeout".into());
    app.reconcile_published_view();
    assert_eq!(app.actions_submitted, 0);

    app.view.machines_unsupported = true;
    app.reconcile_published_view();
    settle(&mut app).await;
    assert_eq!(core.asked(), 1);
}

#[tokio::test]
async fn a_shell_that_ends_at_once_does_not_loop() {
    let core = Core::new();
    let mut app = core.client(vec![]);
    core.publish(&mut app);
    settle(&mut app).await;
    core.publish(&mut app);
    core.shared.lock().unwrap().terminals.clear();
    for _ in 0..3 {
        core.publish(&mut app);
        assert_eq!(app.pending_actions, 0);
    }
    assert_eq!(core.asked(), 1);
}

#[tokio::test]
async fn nothing_is_created_while_the_view_is_not_settled_or_not_empty() {
    let core = Core::new();
    // Not listed yet, then one still being dialled.
    for machines in [None, Some(vec![machine("host-b", "connecting")])] {
        let mut app = core.client(vec![]);
        app.view.machines = machines;
        app.reconcile_published_view();
        assert_eq!(app.actions_submitted, 0);
    }
    // A creation is on its way.
    let mut app = core.client(vec![]);
    app.pending_actions = 1;
    app.reconcile_published_view();
    assert_eq!(app.actions_submitted, 0);
    let connecting = || Link::Connecting { attempt: 1 };
    for (link, rpc) in [(connecting(), Link::Online), (Link::Online, connecting())] {
        let mut app = core.client(vec![]);
        (app.view.link, app.view.rpc) = (link, rpc);
        app.reconcile_published_view();
        assert_eq!(app.actions_submitted, 0);
    }
    // The session has workspaces, if only on another machine.
    let mut app = core.attach(app_multi(
        vec![spaced_term("host-b/t1", "work")],
        vec![machine("host-b", "connected")],
    ));
    app.reconcile_published_view();
    assert_eq!(app.actions_submitted, 0);
}

#[tokio::test]
async fn a_hidden_popup_terminal_is_not_a_workspace() {
    let core = Core::new();
    let mut popup = spaced_term("t9", "work");
    popup.labels.clear();
    popup.labels.insert(popup::POPUP_LABEL.into(), "1".into());
    let mut app = core.client(vec![popup]);
    app.reconcile_published_view();
    settle(&mut app).await;
    assert_eq!(core.asked(), 1);
}
