//! Size ownership notice right after an attach: the reply's grid is
//! newer than the inventory's, which reports it later.
use super::*;

const REPLY: (u16, u16) = (100, 30);

/// Serves the pending attach with a reply at `grid` and paints it.
async fn open_at(
    pane: &mut Pane,
    rx: &mut mpsc::Receiver<PaneEv>,
    accept: &mut mpsc::Receiver<(FakeCore, AttachParams)>,
    grid: (u16, u16),
) -> (FakeCore, AttachParams) {
    let (mut core, params) = timeout(T, accept.recv()).await.unwrap().unwrap();
    let mut terminal = testcore::minimal_terminal();
    terminal["cols"] = json!(grid.0);
    terminal["rows"] = json!(grid.1);
    core.serve_attach(testcore::attach_result(CH, terminal, false))
        .await;
    step_until_live(pane, rx).await;
    paint(pane, rx, &mut core, b"ready").await;
    (core, params)
}

#[tokio::test]
async fn a_stale_inventory_grid_after_a_claiming_attach_does_not_flash_the_notice() {
    // A switch opens a fresh attach at our allocation. The core applies the
    // claim before it replies, but the inventory still shows the old grid
    // until its size event arrives.
    let (mut pane, mut rx, mut accept) = rig();
    pane.allocated(REPLY.0, REPLY.1);
    pane.want(Some(spec(Role::Active)));
    pane.on_view(&live_view(80, 24));
    let _core = open_at(&mut pane, &mut rx, &mut accept, REPLY).await;
    assert!(pane.notice().is_none());
    pane.on_view(&live_view(80, 24));
    assert!(pane.notice().is_none(), "the old grid predates our claim");
    pane.on_view(&live_view(REPLY.0, REPLY.1));
    assert!(pane.notice().is_none());
    assert!(pane.next_wake().is_none(), "the claim's echo arrived");
    pane.on_view(&live_view(90, 30));
    assert!(pane.notice().is_some_and(|notice| notice.take_control));
}

#[tokio::test]
async fn an_inventory_that_catches_up_directly_settles_the_attach_echo() {
    // The next publication already shows the reply's grid, so the core grid
    // does not change. The report still counts: a foreign resize right
    // after it must not wait for the backstop.
    let (mut pane, mut rx, mut accept) = rig();
    pane.allocated(REPLY.0, REPLY.1);
    pane.want(Some(spec(Role::Active)));
    pane.on_view(&live_view(80, 24));
    let _core = open_at(&mut pane, &mut rx, &mut accept, REPLY).await;
    pane.on_view(&live_view(REPLY.0, REPLY.1));
    assert!(
        pane.next_wake().is_none(),
        "the inventory reached the reply"
    );
    pane.on_view(&live_view(90, 30));
    assert!(pane.notice().is_some_and(|notice| notice.take_control));
}

#[tokio::test]
async fn a_retarget_seeded_from_the_view_survives_a_reply_that_beats_the_watcher() {
    // Input-driven switches retarget without a fresh publication. The app
    // seeds the inventory grid from its current view, so the attach knows
    // the inventory still has to report the reply's grid.
    let (mut pane, mut rx, mut accept) = rig();
    pane.allocated(REPLY.0, REPLY.1);
    pane.want(Some(spec(Role::Active)));
    pane.seed_inventory_grid(&live_view(80, 24));
    let _core = open_at(&mut pane, &mut rx, &mut accept, REPLY).await;
    pane.on_view(&live_view(80, 24));
    assert!(pane.notice().is_none(), "the old grid predates our claim");
    pane.on_view(&live_view(REPLY.0, REPLY.1));
    assert!(pane.notice().is_none());
    assert!(pane.next_wake().is_none());
}

#[tokio::test]
async fn seeding_keeps_a_grid_the_inventory_already_published() {
    let (mut pane, _rx, _accept) = rig();
    pane.want(Some(spec(Role::Active)));
    pane.on_view(&live_view(80, 24));
    pane.seed_inventory_grid(&live_view(REPLY.0, REPLY.1));
    assert_eq!(pane.inventory_grid, Some((80, 24)));
}

#[tokio::test]
async fn a_relayed_reply_that_predates_our_claim_does_not_flash_the_notice() {
    // A remote terminal: the reply still carries the old grid while the
    // claim travels. The allocation settles back to that grid during the
    // attach, so the late report of the claim is ours, not another viewer's.
    let (mut pane, mut rx, mut accept) = rig();
    pane.allocated(REPLY.0, REPLY.1);
    pane.want(Some(spec(Role::Active)));
    pane.on_view(&live_view(80, 24));
    pane.allocated(80, 24);
    let (mut core, params) = open_at(&mut pane, &mut rx, &mut accept, (80, 24)).await;
    assert_eq!((params.cols, params.rows), REPLY);
    let resize = read_kind(&mut core, CH, Kind::Resize).await;
    assert_eq!(resize.payload, [80, 0, 24, 0]);
    pane.on_view(&live_view(REPLY.0, REPLY.1));
    assert!(pane.notice().is_none(), "the claim's late report is ours");
    pane.on_view(&live_view(80, 24));
    assert!(pane.notice().is_none());
    assert!(pane.next_wake().is_none(), "every report arrived");
}
