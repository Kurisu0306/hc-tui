//! Size ownership notice during local resizes. Each case runs on both
//! report paths: ordered stream RESIZE, and the inventory that an active
//! pane on official `hc` relies on (`resize_notifications: false`).
use super::*;

#[derive(Clone, Copy)]
enum Path {
    Stream,
    Inventory,
}

/// A painted active pane at the reply's 80×24. The inventory path starts
/// from a matching inventory grid, as the watcher has one before attach.
async fn live(path: Path) -> (Pane, mpsc::Receiver<PaneEv>, FakeCore) {
    let (mut pane, mut rx, mut accept) = rig();
    pane.want(Some(spec(Role::Active)));
    let mut core = serve(&mut accept, matches!(path, Path::Stream)).await;
    step_until_live(&mut pane, &mut rx).await;
    paint(&mut pane, &mut rx, &mut core, b"ready").await;
    if let Path::Inventory = path {
        pane.on_view(&live_view(80, 24));
    }
    (pane, rx, core)
}

async fn report(
    pane: &mut Pane,
    rx: &mut mpsc::Receiver<PaneEv>,
    core: &mut FakeCore,
    path: Path,
    cols: u8,
) {
    match path {
        Path::Stream => {
            core.send_stream(CH, Kind::Resize, &[cols, 0, 24, 0]).await;
            timeout(T, async {
                while !matches!(&pane.state,
                    State::Live(live) if live.core_grid == (cols.into(), 24))
                {
                    step(pane, rx).await;
                }
            })
            .await
            .unwrap();
        }
        Path::Inventory => pane.on_view(&live_view(cols.into(), 24)),
    }
}

async fn request(pane: &mut Pane, core: &mut FakeCore, cols: u16) {
    pane.allocated(cols, 24);
    let resize = read_kind(core, CH, Kind::Resize).await;
    assert_eq!(resize.payload.as_slice(), &[cols as u8, 0, 24, 0]);
}

macro_rules! on_both_paths {
    ($($case:ident),* $(,)?) => {$(
        mod $case {
            #[tokio::test]
            async fn stream() {
                super::$case(super::Path::Stream).await;
            }
            #[tokio::test]
            async fn inventory() {
                super::$case(super::Path::Inventory).await;
            }
        }
    )*};
}

on_both_paths!(
    delayed_reports_during_a_drag_do_not_flash_the_notice,
    a_foreign_grid_after_our_echo_offers_control_at_once,
    a_foreign_grid_during_our_resizes_waits_for_our_echoes,
    a_missing_echo_offers_control_at_the_backstop,
);

async fn delayed_reports_during_a_drag_do_not_flash_the_notice(path: Path) {
    let (mut pane, mut rx, mut core) = live(path).await;
    // The drag crosses the same size twice before the core reports catch up.
    for cols in [81, 82, 81] {
        request(&mut pane, &mut core, cols).await;
        assert!(pane.notice().is_none());
    }
    // A slow remote round trip: reports arrive long after the requests.
    let slow = Instant::now() + std::time::Duration::from_millis(500);
    assert!(!pane.fire_retry(slow));
    assert!(pane.notice().is_none());
    for cols in [81, 82, 81] {
        report(&mut pane, &mut rx, &mut core, path, cols).await;
        assert!(pane.notice().is_none());
    }
    assert!(
        pane.next_wake().is_none(),
        "every echo arrived: no backstop wake"
    );
}

async fn a_foreign_grid_after_our_echo_offers_control_at_once(path: Path) {
    let (mut pane, mut rx, mut core) = live(path).await;
    request(&mut pane, &mut core, 81).await;
    report(&mut pane, &mut rx, &mut core, path, 81).await;
    assert!(pane.notice().is_none());
    report(&mut pane, &mut rx, &mut core, path, 90).await;
    assert!(pane.notice().is_some_and(|notice| notice.take_control));
    assert!(pane.next_wake().is_none());
}

async fn a_foreign_grid_during_our_resizes_waits_for_our_echoes(path: Path) {
    let (mut pane, mut rx, mut core) = live(path).await;
    for cols in [81, 82] {
        request(&mut pane, &mut core, cols).await;
    }
    report(&mut pane, &mut rx, &mut core, path, 90).await;
    assert!(pane.notice().is_none(), "our requests are still in flight");
    report(&mut pane, &mut rx, &mut core, path, 82).await;
    assert!(pane.notice().is_none());
    report(&mut pane, &mut rx, &mut core, path, 90).await;
    assert!(pane.notice().is_some_and(|notice| notice.take_control));
}

async fn a_missing_echo_offers_control_at_the_backstop(path: Path) {
    let (mut pane, mut rx, mut core) = live(path).await;
    request(&mut pane, &mut core, 81).await;
    let due = pane.next_wake().expect("echo backstop armed");
    assert!(!pane.fire_retry(due - std::time::Duration::from_millis(1)));
    assert!(pane.notice().is_none());
    assert!(
        pane.fire_retry(due),
        "redraw even without another core event"
    );
    assert!(pane.notice().is_some_and(|notice| notice.take_control));
    assert!(pane.next_wake().is_none(), "the backstop is one-shot");
    report(&mut pane, &mut rx, &mut core, path, 81).await;
    assert!(pane.notice().is_none());
}

#[tokio::test]
async fn a_repeated_inventory_publish_is_not_another_report() {
    let (mut pane, mut rx, mut core) = live(Path::Inventory).await;
    for cols in [81, 82, 81] {
        request(&mut pane, &mut core, cols).await;
    }
    // An unrelated publish repeats the first step's grid: it must not
    // settle the drag's second 81.
    for _ in 0..2 {
        report(&mut pane, &mut rx, &mut core, Path::Inventory, 81).await;
    }
    report(&mut pane, &mut rx, &mut core, Path::Inventory, 82).await;
    assert!(pane.notice().is_none(), "the last 81 is still in flight");
    report(&mut pane, &mut rx, &mut core, Path::Inventory, 81).await;
    assert!(pane.notice().is_none());
    assert!(pane.next_wake().is_none());
}
