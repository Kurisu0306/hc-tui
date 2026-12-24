//! An input-driven switch retargets the focused pane without a fresh
//! publication, so the attach reply can beat the next watcher view.
use super::pane_cache::{drive_until, next_attach, with_openers};
use super::*;
use crate::testcore;
use hc_proto::frame::Kind;

#[tokio::test]
async fn a_switch_does_not_flash_the_size_notice_for_the_inventory_grid() {
    let mut app = app_with(&["t1", "t2"]);
    app.area = (120, 40);
    let mut requests = with_openers(&mut app);
    // Keyboard and mouse routing retarget without `on_view`.
    app.focused = Some("t1".into());
    app.refresh_projection();
    app.sync_target();
    let (mut core, params) = next_attach(&mut app, &mut requests).await;
    let grid = (params.cols, params.rows);
    let inventory = app.view.inventory.get("t1").unwrap();
    assert_ne!(grid, (inventory.cols, inventory.rows));
    // The core applied our claim before replying.
    let mut terminal = crate::sidebar::fixture::term("t1");
    (terminal.cols, terminal.rows) = grid;
    core.serve_attach(testcore::attach_result(
        1,
        serde_json::to_value(terminal).unwrap(),
        false,
    ))
    .await;
    core.send_stream(1, Kind::Data, b"\x1b[?9001lready").await;
    drive_until(&mut app, |app| app.pane.has_fresh_paint()).await;
    // A publication from before the claim's size event.
    let view = app.view.clone();
    app.pane.on_view(&view);
    assert!(app.pane.notice().is_none());
}
