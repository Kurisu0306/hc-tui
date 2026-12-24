//! Tests for ordered `SIZE_CONTROL`, `FACTS.size`, and mode 2048 reply suppression.

use super::*;
use hc_proto::frame::Frame;

async fn serve_size_control(
    accept: &mut mpsc::Receiver<(FakeCore, AttachParams)>,
    initial_cols: u16,
    initial_rows: u16,
) -> (FakeCore, serde_json::Value) {
    let (mut core, _params) = timeout(T, accept.recv())
        .await
        .expect("accept deadline")
        .expect("accept");
    let hello = core.read_hello().await;
    assert_eq!(hello["method"], "hello");
    core.answer_hello(
        true,
        testcore::METHODS,
        &[
            hc_proto::hello::feature::AUTOMATIC_INPUT,
            hc_proto::hello::feature::RESIZE_NOTIFICATIONS,
            hc_proto::hello::feature::SIZE_CONTROL,
        ],
    )
    .await;
    let req = core.read_request().await;
    assert_eq!(req["method"], "terminal.attach");
    assert_eq!(req["params"]["size_control"], true);
    let mut term = testcore::minimal_terminal();
    term["cols"] = json!(initial_cols);
    term["rows"] = json!(initial_rows);
    let mut result = testcore::attach_result(CH, term, true);
    result["size_control"] = json!(true);
    core.reply(&req["id"], result).await;
    (core, req)
}

async fn send_size_control(
    pane: &mut Pane,
    rx: &mut mpsc::Receiver<PaneEv>,
    core: &mut FakeCore,
    cols: u16,
    rows: u16,
    leads: bool,
) {
    core.send(&Frame::size_control(CH, cols, rows, leads).encode())
        .await;
    timeout(T, async {
        loop {
            let ev = rx.recv().await.expect("pane event channel");
            let matched = matches!(
                &ev,
                PaneEv::Out {
                    generation,
                    out: Output::SizeControl {
                        cols: c,
                        rows: r,
                        leads: l,
                    },
                } if *generation == pane.generation && (*c, *r, *l) == (cols, rows, leads)
            );
            pane.on_event(ev, Instant::now());
            if matched {
                break;
            }
        }
    })
    .await
    .expect("SIZE_CONTROL event deadline");
}

#[tokio::test]
async fn size_control_initial_and_same_size_handoffs_drive_authoritative_ownership() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.allocate(80, 24, SizeIntent::Passive);
    pane.want_with_intent(Some(spec(Role::Active)), OpenIntent::PASSIVE);
    let (mut core, req) = serve_size_control(&mut accept, 100, 30).await;
    assert_eq!(req["params"]["resumed"], true);
    step_until_live(&mut pane, &mut rx).await;

    // Initial SIZE_CONTROL arrives before first paint with core grid + leads=false.
    send_size_control(&mut pane, &mut rx, &mut core, 100, 30, false).await;
    paint(&mut pane, &mut rx, &mut core, b"hello").await;
    assert_eq!(pane.vt().unwrap().size().unwrap(), (100, 30));
    assert_eq!(pane.is_passive_size(), Some("t7"));
    assert_eq!(pane.size_owned_grid(), None);
    assert!(pane.notice().is_some_and(|n| n.take_control));

    // Take control: core sends SIZE_CONTROL with our grid and leads=true.
    pane.take_control();
    let resize = read_kind(&mut core, CH, Kind::Resize).await;
    assert_eq!(resize.payload, [80, 0, 24, 0]);
    send_size_control(&mut pane, &mut rx, &mut core, 80, 24, true).await;
    assert_eq!(pane.vt().unwrap().size().unwrap(), (80, 24));
    assert_eq!(pane.size_owned_grid(), Some(("t7", (80, 24))));
    assert_eq!(pane.is_passive_size(), None);
    assert!(pane.notice().is_none());

    // Same-size leadership handoff drops ownership immediately without grid change.
    send_size_control(&mut pane, &mut rx, &mut core, 80, 24, false).await;
    assert_eq!(pane.is_passive_size(), Some("t7"));
    assert_eq!(pane.size_owned_grid(), None);

    // Regaining leadership at the same size restores ownership.
    send_size_control(&mut pane, &mut rx, &mut core, 80, 24, true).await;
    assert_eq!(pane.size_owned_grid(), Some(("t7", (80, 24))));
    assert_eq!(pane.is_passive_size(), None);
}

#[tokio::test]
async fn passive_allocation_sends_facts_size_on_size_control_and_nothing_on_legacy() {
    // Negotiated size_control: passive allocation sends FACTS with `size`, never RESIZE.
    let (mut pane, mut rx, mut accept) = rig();
    pane.set_host_facts(HostFacts {
        cell_px: Some((9, 18)),
        ..HostFacts::default()
    });
    pane.allocate(80, 24, SizeIntent::Passive);
    pane.want_with_intent(Some(spec(Role::Active)), OpenIntent::PASSIVE);
    let (mut core, _) = serve_size_control(&mut accept, 100, 30).await;
    step_until_live(&mut pane, &mut rx).await;
    send_size_control(&mut pane, &mut rx, &mut core, 100, 30, false).await;
    let initial_facts = read_kind(&mut core, CH, Kind::Facts).await;
    let initial_json: serde_json::Value = serde_json::from_slice(&initial_facts.payload).unwrap();
    assert_eq!(initial_json["cell"], json!([9, 18]));
    assert_eq!(initial_json["size"], json!({"cols": 80, "rows": 24}));

    pane.allocate(120, 36, SizeIntent::Passive);
    let facts = read_kind(&mut core, CH, Kind::Facts).await;
    let parsed: serde_json::Value = serde_json::from_slice(&facts.payload).unwrap();
    assert_eq!(parsed["cell"], json!([9, 18]));
    assert_eq!(parsed["size"], json!({"cols": 120, "rows": 36}));
    no_kind(&mut core, CH, &[Kind::Resize], 30).await;
    assert_eq!(pane.is_passive_size(), Some("t7"));

    // Legacy core (no size_control): passive allocation sends neither FACTS nor RESIZE.
    let (mut legacy_pane, mut legacy_rx, mut legacy_accept) = rig();
    legacy_pane.allocate(80, 24, SizeIntent::Passive);
    legacy_pane.want_with_intent(Some(spec(Role::Active)), OpenIntent::PASSIVE);
    let mut legacy_core = serve(&mut legacy_accept, true).await;
    step_until_live(&mut legacy_pane, &mut legacy_rx).await;
    legacy_pane.allocate(120, 36, SizeIntent::Passive);
    no_kind(&mut legacy_core, CH, &[Kind::Facts, Kind::Resize], 30).await;
}

#[tokio::test]
async fn negotiated_size_control_suppresses_local_mode_2048_replies_only() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.set_kitty_graphics(true);
    pane.want(Some(spec(Role::Active)));
    let (mut core, _) = serve_size_control(&mut accept, 80, 24).await;
    step_until_live(&mut pane, &mut rx).await;
    send_size_control(&mut pane, &mut rx, &mut core, 80, 24, true).await;

    // Enable mode 2048 and update cell pitch: local CSI 48;...t replies must be suppressed.
    paint(&mut pane, &mut rx, &mut core, b"\x1b[?2048h").await;
    no_kind(&mut core, CH, &[Kind::AutomaticInput, Kind::Data], 30).await;

    pane.set_host_facts(HostFacts {
        cell_px: Some((10, 20)),
        ..HostFacts::default()
    });
    let facts = read_kind(&mut core, CH, Kind::Facts).await;
    let parsed: serde_json::Value = serde_json::from_slice(&facts.payload).unwrap();
    assert_eq!(parsed["cell"], json!([10, 20]));
    no_kind(&mut core, CH, &[Kind::AutomaticInput, Kind::Data], 30).await;

    // Non-2048 queries (XTWINOPS cell size) still reply normally.
    paint(&mut pane, &mut rx, &mut core, b"\x1b[16t").await;
    let reply = read_kind(&mut core, CH, Kind::AutomaticInput).await;
    assert_eq!(reply.payload, b"\x1b[6;20;10t");
}

#[tokio::test]
async fn size_control_observer_resizes_in_place_without_replacement_repaint() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.want(Some(spec(Role::Observe)));
    let (mut core, _) = serve_size_control(&mut accept, 80, 24).await;
    step_until_live(&mut pane, &mut rx).await;
    send_size_control(&mut pane, &mut rx, &mut core, 80, 24, false).await;
    paint(&mut pane, &mut rx, &mut core, b"before").await;
    assert_eq!(pane.vt().unwrap().size().unwrap(), (80, 24));

    // Ordinary resize sends SIZE_CONTROL followed by normal live output (no ?9001).
    send_size_control(&mut pane, &mut rx, &mut core, 110, 35, false).await;
    assert_eq!(pane.vt().unwrap().size().unwrap(), (110, 35));
    raw_paint(&mut pane, &mut rx, &mut core, b" after").await;
    let frame = pane.vt().unwrap().frame(0).unwrap();
    let row0: String = frame.rows[0]
        .cells
        .iter()
        .map(|c| c.text.as_str())
        .collect();
    assert!(row0.contains("before after"), "row0={row0:?}");
}

#[test]
fn without_mode_2048_replies_strips_only_csi_48_t() {
    let mixed = concat!(
        "\x1b[?62;22c",
        "\x1b[48;24;80;384;640t",
        "\x1b[48;5;196m",
        "\x1b[?2048;1$y",
        "\x1b[48;40;120;800;1200t",
        "\x1b[6;20;10t"
    );
    assert_eq!(
        tasks::without_mode_2048_replies(mixed.as_bytes()),
        b"\x1b[?62;22c\x1b[48;5;196m\x1b[?2048;1$y\x1b[6;20;10t"
    );
    assert_eq!(
        tasks::without_mode_2048_replies(b"\x1b[48;t\x1b[48;24;80"),
        b"\x1b[48;t\x1b[48;24;80"
    );
}
