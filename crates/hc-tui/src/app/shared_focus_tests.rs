//! Multi-client shared-layout and shared-focus sizing regression tests.
use super::*;
use crate::operations::{LocalLayoutEffect, Outcome, Written};
use crate::testcore;
use hc_proto::client::Attach;
use hc_proto::frame::Kind;
use hc_proto::terminal::AttachParams;
use hc_proto::watch::{DocKey, Document};
use ratatui::backend::TestBackend;
use serde_json::json;
use tokio::time::timeout;

const CH: u32 = 7;

fn attach_opens(accepted: mpsc::Sender<(testcore::FakeCore, AttachParams)>) -> OpenAttach {
    Arc::new(move |params| {
        let accepted = accepted.clone();
        Box::pin(async move {
            let (core, read, write) = testcore::pair(64 * 1024);
            accepted.send((core, params.clone())).await.unwrap();
            Attach::open(read, write, None, &params).await
        })
    })
}

fn make_term(
    addr: &str,
    tab: &str,
    created_ms: u64,
    cols: u16,
    rows: u16,
) -> hc_proto::terminal::Terminal {
    let mut t = crate::sidebar::fixture::term(addr);
    t.pid = Some(100 + created_ms as u32);
    t.created_ms = created_ms;
    t.cols = cols;
    t.rows = rows;
    t.labels.insert("herdr.space".into(), "work".into());
    t.labels.insert("herdr.tab".into(), tab.into());
    t
}

fn test_app(
    terms: Vec<hc_proto::terminal::Terminal>,
) -> (App, mpsc::Receiver<(testcore::FakeCore, AttachParams)>) {
    let (rpc_tx, _rpc_rx) = mpsc::channel(1);
    let (rpc, sub) = testcore::openers(rpc_tx);
    let watcher = Watcher::with_openers(rpc, sub, hc_proto::watch::WatchParams::default());
    let (accepted, requests) = mpsc::channel(32);
    let open = attach_opens(accepted);
    let config = crate::config::Config::default();
    let shell = crate::chrome::ClientShellConfig::from_config(
        &config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    let mut app = App::new(
        watcher,
        open,
        config.live_keybinds(),
        shell,
        Arc::new(Probe::default()),
    );
    let mut view = View {
        link: hc_proto::watch::Link::Online,
        rpc: hc_proto::watch::Link::Online,
        core: Some(hc_proto::hello::CoreInfo {
            id: "id-host-a".into(),
            name: "host-a".into(),
            hostname: None,
        }),
        machines: Some(vec![]),
        ..Default::default()
    };
    view.inventory_mut().replace(1, terms);
    app.view = view;
    app.area = (120, 40);
    (app, requests)
}

async fn serve_next(
    requests: &mut mpsc::Receiver<(testcore::FakeCore, AttachParams)>,
    app: &App,
) -> (testcore::FakeCore, AttachParams) {
    let (mut core, params) = timeout(testcore::DEADLINE, requests.recv())
        .await
        .expect("attach accept deadline")
        .expect("attach accept");
    let terminal = serde_json::to_value(app.view.inventory.get(&params.terminal).unwrap()).unwrap();
    core.serve_attach(testcore::attach_result(CH, terminal, true))
        .await;
    (core, params)
}

async fn drain_events(app: &mut App) {
    tokio::task::yield_now().await;
    while let Ok(ev) = app.pane_rx.try_recv() {
        app.pane_event(ev, Instant::now());
    }
}

async fn drive_one(app: &mut App) {
    let ev = timeout(testcore::DEADLINE, app.pane_rx.recv())
        .await
        .expect("pane event deadline")
        .expect("pane event channel");
    app.pane_event(ev, Instant::now());
}

async fn assert_no_claiming_frames(core: &mut testcore::FakeCore, ms: u64) {
    let deadline = Instant::now() + std::time::Duration::from_millis(ms);
    loop {
        let remain = deadline.saturating_duration_since(Instant::now());
        if remain.is_zero() {
            return;
        }
        match timeout(remain, core.try_read_frame()).await {
            Ok(Some(frame)) => {
                assert!(
                    frame.kind != Kind::Resize && frame.kind != Kind::Data,
                    "unexpected claiming frame: {:?}",
                    frame.kind
                );
                if frame.kind == Kind::Focus {
                    assert_eq!(frame.payload.as_slice(), &[0], "unexpected positive FOCUS");
                }
            }
            _ => return,
        }
    }
}

fn set_layout_doc(app: &mut App, version: u64, value: serde_json::Value) {
    app.view.documents_mut().insert(
        DocKey {
            machine: None,
            name: "hc-tui".into(),
        },
        Arc::new(Document {
            value,
            version,
            ..Default::default()
        }),
    );
}

fn draw_now(app: &mut App, term: &mut Terminal<TestBackend>) {
    let now = Instant::now();
    app.sched.force_due(now);
    app.maybe_draw(term, now).unwrap();
}

#[tokio::test]
async fn shared_focus_follow_opens_passive_active_and_lease_while_keeping_warm_vt() {
    let (mut app, mut requests) = test_app(vec![
        make_term("t1", "tab1", 1, 150, 45),
        make_term("t2", "tab2", 2, 150, 45),
    ]);
    let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();

    // Startup bootstrap onto t1 + initial draw settles startup geometry.
    app.reconcile_published_view();
    assert_eq!(app.focused.as_deref(), Some("t1"));
    draw_now(&mut app, &mut term);

    // Serve t1 Active + t1 SizeLease (startup claims under default "auto").
    let mut initial = Vec::new();
    for _ in 0..2 {
        let (core, params) = serve_next(&mut requests, &app).await;
        assert!(!params.resumed, "startup attach claims under auto");
        initial.push((core, params));
    }
    timeout(testcore::DEADLINE, async {
        while app.pane.status_label(Instant::now()).contains("attaching") {
            drive_one(&mut app).await;
        }
    })
    .await
    .unwrap();
    drain_events(&mut app).await;

    // Warm observer for t2 (as if client previously visited t2).
    let mut obs = app.new_tiled_pane();
    obs.want(Some(Spec {
        terminal: "t2".into(),
        role: Role::Observe,
    }));
    app.observers.insert("t2".into(), obs);
    let (mut obs_core, obs_params) = serve_next(&mut requests, &app).await;
    assert!(obs_params.observe);
    timeout(testcore::DEADLINE, async {
        while app.observers["t2"]
            .status_label(Instant::now())
            .contains("attaching")
        {
            drive_one(&mut app).await;
        }
    })
    .await
    .unwrap();
    obs_core
        .send_stream(CH, Kind::Data, b"\x1b[?9001lwarm observer content")
        .await;
    timeout(testcore::DEADLINE, async {
        while !app.observers["t2"].has_fresh_paint() {
            drive_one(&mut app).await;
        }
    })
    .await
    .unwrap();
    let warm_vt_id = app.observers["t2"].vt_ref().unwrap().id();

    // Another client publishes shared focus -> t2.
    set_layout_doc(&mut app, 2, json!({"schema": 1, "focus": "t2"}));
    app.reconcile_published_view();
    assert_eq!(app.focused.as_deref(), Some("t2"));
    draw_now(&mut app, &mut term);
    let mut need_pane_sync = false;
    app.post_draw_sync(wake::WakeKind::View, &mut need_pane_sync);

    // Collect the new attaches triggered by following t2:
    // t2 Active (warm + passive), t2 SizeLease (passive), and optional t1 Observe.
    let mut t2_active: Option<(testcore::FakeCore, AttachParams)> = None;
    let mut t2_lease: Option<(testcore::FakeCore, AttachParams)> = None;
    while t2_active.is_none() || t2_lease.is_none() {
        let (core, params) = serve_next(&mut requests, &app).await;
        if params.terminal == "t2" && !params.observe {
            if t2_active.is_none() {
                t2_active = Some((core, params));
            } else {
                t2_lease = Some((core, params));
            }
        }
    }
    let (mut active_core, active_params) = t2_active.unwrap();
    let (mut lease_core, lease_params) = t2_lease.unwrap();
    assert!(active_params.resumed, "shared focus Active must be passive");
    assert_eq!(
        active_params.history, 0,
        "shared focus Active must keep warm VT reuse"
    );
    assert!(
        lease_params.resumed,
        "shared focus SizeLease must be passive"
    );
    assert_eq!(lease_params.history, 0);

    // Reach Live on both wires and verify zero claiming frames.
    timeout(testcore::DEADLINE, async {
        while app.pane.status_label(Instant::now()).contains("attaching") {
            drive_one(&mut app).await;
        }
    })
    .await
    .unwrap();
    drain_events(&mut app).await;
    assert_no_claiming_frames(&mut active_core, 50).await;
    assert_no_claiming_frames(&mut lease_core, 50).await;

    // First paint adopts the warm observer VT (same VT id, no cold history drop).
    active_core
        .send_stream(
            CH,
            Kind::Data,
            b"\x18\x1b[!p\x1b[H\x1b[2Jwarm live\x1b[?9001l",
        )
        .await;
    timeout(testcore::DEADLINE, async {
        while !app.pane.has_fresh_paint() {
            drive_one(&mut app).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(app.pane.vt_ref().unwrap().id(), warm_vt_id);
}

#[tokio::test]
async fn shared_split_and_ratio_keep_existing_live_active_and_leases_passive() {
    let (mut app, mut requests) = test_app(vec![make_term("t1", "tab1", 1, 150, 45)]);
    let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();

    // Start with only t1 in the tab layout.
    app.focused = Some("t1".into());
    app.refresh_projection();
    let tab_id = app.projection.snapshot.focused_tab_id.clone().unwrap();
    let tab_key = crate::project::layout_key(None, &tab_id);
    set_layout_doc(
        &mut app,
        1,
        json!({"schema":1,"focus":"t1","tabs":{tab_key.clone():{"root":{"type":"pane","terminal":"t1"}}}}),
    );
    app.reconcile_published_view();
    draw_now(&mut app, &mut term);

    // Serve t1 Active and t1 SizeLease and drain initial startup claims.
    let mut t1_cores = Vec::new();
    for _ in 0..2 {
        let (core, params) = serve_next(&mut requests, &app).await;
        assert_eq!(params.terminal, "t1");
        assert!(!params.observe);
        t1_cores.push(core);
    }
    timeout(testcore::DEADLINE, async {
        while app.pane.status_label(Instant::now()).contains("attaching") {
            drive_one(&mut app).await;
        }
    })
    .await
    .unwrap();
    drain_events(&mut app).await;
    // Paint t1 Active (first attach is Active because sync_target runs before maybe_draw).
    t1_cores[0]
        .send_stream(CH, Kind::Data, b"\x1b[?9001lready")
        .await;
    timeout(testcore::DEADLINE, async {
        while !app.pane.has_fresh_paint() {
            drive_one(&mut app).await;
        }
    })
    .await
    .unwrap();
    // Drain startup RESIZE/FOCUS frames on both t1 wires.
    for core in &mut t1_cores {
        while timeout(std::time::Duration::from_millis(30), core.try_read_frame())
            .await
            .ok()
            .flatten()
            .is_some()
        {}
    }
    let before_t1_size = app.pane.allocated_size();

    // Another client creates t2 and splits t1 with t2 (same focus t1, smaller geometry for t1).
    app.view.inventory_mut().replace(
        2,
        vec![
            make_term("t1", "tab1", 1, 150, 45),
            make_term("t2", "tab1", 2, 150, 45),
        ],
    );
    set_layout_doc(
        &mut app,
        2,
        json!({"schema":1,"focus":"t1","tabs":{tab_key.clone():{"root":{
            "type":"split","vertical":false,"ratio":0.5,
            "first":{"type":"pane","terminal":"t1"},
            "second":{"type":"pane","terminal":"t2"}
        }}}}),
    );
    app.reconcile_published_view();
    draw_now(&mut app, &mut term);

    let after_t1_size = app.pane.allocated_size();
    assert_ne!(
        before_t1_size, after_t1_size,
        "split must shrink t1 locally"
    );

    // Serve newly opened t2 observer + t2 SizeLease; t2 SizeLease MUST be passive.
    let mut t2_lease = None;
    for _ in 0..2 {
        let (core, params) = serve_next(&mut requests, &app).await;
        assert_eq!(params.terminal, "t2");
        if !params.observe {
            assert!(params.resumed, "shared split SizeLease must be passive");
            t2_lease = Some(core);
        }
    }
    drain_events(&mut app).await;

    // Neither existing live t1 wire (Active or SizeLease) nor new t2 SizeLease may send RESIZE.
    for core in &mut t1_cores {
        assert_no_claiming_frames(core, 50).await;
    }
    assert_no_claiming_frames(t2_lease.as_mut().unwrap(), 50).await;

    // Another client changes split ratio to 0.7 -> still zero RESIZE frames.
    set_layout_doc(
        &mut app,
        3,
        json!({"schema":1,"focus":"t1","tabs":{tab_key:{"root":{
            "type":"split","vertical":false,"ratio":0.7,
            "first":{"type":"pane","terminal":"t1"},
            "second":{"type":"pane","terminal":"t2"}
        }}}}),
    );
    app.reconcile_published_view();
    draw_now(&mut app, &mut term);
    drain_events(&mut app).await;
    let ratio_t1_size = app.pane.allocated_size();
    assert_ne!(ratio_t1_size, after_t1_size);
    for core in &mut t1_cores {
        assert_no_claiming_frames(core, 50).await;
    }
    assert_no_claiming_frames(t2_lease.as_mut().unwrap(), 50).await;

    // Now the local user types into t1: Active wire syncs the updated local allocation BEFORE DATA.
    app.pane
        .key(&crate::app::input::TerminalKey::new(hc_vt::KeyInput {
            key: hc_vt::Key::Char('z'),
            mods: hc_vt::Mods::NONE,
            action: hc_vt::Action::Press,
        }));
    let first = timeout(testcore::DEADLINE, t1_cores[0].read_stream(CH))
        .await
        .unwrap();
    let second = timeout(testcore::DEADLINE, t1_cores[0].read_stream(CH))
        .await
        .unwrap();
    assert_eq!(first.kind, Kind::Resize);
    assert_eq!(
        first.payload.as_slice(),
        &[
            ratio_t1_size.0.to_le_bytes()[0],
            ratio_t1_size.0.to_le_bytes()[1],
            ratio_t1_size.1.to_le_bytes()[0],
            ratio_t1_size.1.to_le_bytes()[1],
        ]
    );
    assert_eq!(second.kind, Kind::Data);
    assert_eq!(second.payload.as_slice(), b"z");
}

#[tokio::test]
async fn remote_close_fallback_opens_passively_while_local_switch_and_resize_claim() {
    let (mut app, mut requests) = test_app(vec![
        make_term("t1", "tab1", 1, 150, 45),
        make_term("t2", "tab2", 2, 150, 45),
    ]);
    let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();

    // Startup bootstrap onto t1.
    app.reconcile_published_view();
    draw_now(&mut app, &mut term);
    for _ in 0..2 {
        let (_core, _params) = serve_next(&mut requests, &app).await;
    }
    drain_events(&mut app).await;

    // Remote client closes t1 (t1 disappears from inventory): fallback to t2 must be passive.
    app.view
        .inventory_mut()
        .replace(2, vec![make_term("t2", "tab2", 2, 150, 45)]);
    app.reconcile_published_view();
    assert_eq!(app.focused.as_deref(), Some("t2"));
    let (mut t2_active, p_fallback) = serve_next(&mut requests, &app).await;
    assert_eq!(p_fallback.terminal, "t2");
    assert!(p_fallback.resumed, "remote close fallback must be passive");
    timeout(testcore::DEADLINE, async {
        while app.pane.status_label(Instant::now()).contains("attaching") {
            drive_one(&mut app).await;
        }
    })
    .await
    .unwrap();
    assert_no_claiming_frames(&mut t2_active, 40).await;

    // Local window resize STILL claims under default "auto".
    app.on_input(
        UiEvent::Resize {
            cols: 100,
            rows: 35,
        },
        100,
    );
    let mut resized_term = Terminal::new(TestBackend::new(100, 35)).unwrap();
    draw_now(&mut app, &mut resized_term);
    let frame = timeout(testcore::DEADLINE, async {
        loop {
            let f = t2_active.read_stream(CH).await;
            if f.kind == Kind::Resize {
                return f;
            }
        }
    })
    .await
    .expect("local resize must claim under auto");
    let expected = app.pane.allocated_size();
    assert_eq!(
        frame.payload.as_slice(),
        &[
            expected.0.to_le_bytes()[0],
            expected.0.to_le_bytes()[1],
            expected.1.to_le_bytes()[0],
            expected.1.to_le_bytes()[1],
        ]
    );
}

#[tokio::test]
async fn pending_local_creation_claims_when_inventory_arrives_unless_superseded() {
    let (mut app, mut requests) = test_app(vec![
        make_term("t1", "tab1", 1, 150, 45),
        make_term("t2", "tab2", 2, 150, 45),
    ]);
    let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();

    app.reconcile_published_view();
    app.sched.mark_dirty(Instant::now());
    app.maybe_draw(&mut term, Instant::now()).unwrap();
    for _ in 0..2 {
        let (_core, _params) = serve_next(&mut requests, &app).await;
    }
    drain_events(&mut app).await;

    // Simulate a submitted Create("t3") whose Written reply lands BEFORE t3 enters inventory.
    app.pending_actions = 1;
    app.actions_submitted = 1;
    app.sizing.record_submit(1);
    let written = Written {
        core: "id-host-a".into(),
        document: crate::structure::Document {
            schema: 1,
            focus: Some("t3".into()),
            ..Default::default()
        },
        version: 2,
        created: None,
        local_effect: LocalLayoutEffect {
            focus: Some("t3".into()),
            geometry_changed: true,
            ..Default::default()
        },
    };
    app.on_operation(Some(Ok(Outcome::Written(Box::new(written)))));
    assert_eq!(
        app.focused.as_deref(),
        Some("t1"),
        "waiting for t3 in inventory"
    );

    // Inventory now publishes t3: pending local effect focuses t3 with a claiming attach.
    app.view.inventory_mut().replace(
        2,
        vec![
            make_term("t1", "tab1", 1, 150, 45),
            make_term("t2", "tab2", 2, 150, 45),
            make_term("t3", "tab3", 3, 150, 45),
        ],
    );
    app.reconcile_published_view();
    assert_eq!(app.focused.as_deref(), Some("t3"));
    let (_core, params) = serve_next(&mut requests, &app).await;
    assert_eq!(params.terminal, "t3");
    assert!(!params.resumed, "local creation must claim under auto");

    // Now test superseding: submit Create("t4"), user clicks t2 locally before Written lands.
    app.pending_actions = 1;
    app.actions_submitted = 2;
    app.sizing.record_submit(2);
    app.focus_pane("t2".into());
    assert_eq!(app.focused.as_deref(), Some("t2"));
    let written_late = Written {
        core: "id-host-a".into(),
        document: crate::structure::Document {
            schema: 1,
            focus: Some("t2".into()),
            ..Default::default()
        },
        version: 3,
        created: None,
        local_effect: LocalLayoutEffect {
            focus: Some("t4".into()),
            geometry_changed: true,
            ..Default::default()
        },
    };
    app.view.inventory_mut().replace(
        3,
        vec![
            make_term("t1", "tab1", 1, 150, 45),
            make_term("t2", "tab2", 2, 150, 45),
            make_term("t3", "tab3", 3, 150, 45),
            make_term("t4", "tab4", 4, 150, 45),
        ],
    );
    app.on_operation(Some(Ok(Outcome::Written(Box::new(written_late)))));
    assert_eq!(
        app.focused.as_deref(),
        Some("t2"),
        "newer local selection must supersede older creation focus"
    );
}
