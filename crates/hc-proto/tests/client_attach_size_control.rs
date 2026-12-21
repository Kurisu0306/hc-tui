//! Protocol tests for official `SIZE_CONTROL` (kind 7, core -> viewer),
//! `FACTS.size`, and coexistence with fork `quiet_human_release` (kind 7, viewer -> core).

mod common;

use std::time::Duration;

use common::attach::{joined, opening, params};
use common::fakecore::{ALL_METHODS, attach_result, pair};
use common::minimal_terminal;
use hc_proto::client::Output;
use hc_proto::frame::{Frame, Kind};
use hc_proto::terminal::{Display, InitialSize};
use serde_json::json;
use tokio::sync::oneshot;
use tokio::time::timeout;

const T: Duration = Duration::from_secs(5);

#[tokio::test]
async fn size_control_negotiation_requires_request_hello_and_reply() {
    for (request, advertised, reply, expected) in [
        (true, true, true, true),
        (true, false, true, false),
        (true, true, false, false),
        (false, true, true, false),
    ] {
        let (mut core, read, write) = pair(16 * 1024);
        let server = tokio::spawn(async move {
            let features: &[&str] = if advertised { &["size_control"] } else { &[] };
            let mut result = attach_result(1, minimal_terminal(), true, true);
            result["size_control"] = json!(reply);
            let req = core.serve_attach(ALL_METHODS, features, result).await;
            assert_eq!(
                req["params"].get("size_control").and_then(|v| v.as_bool()),
                (request && advertised).then_some(true),
                "size_control param must only be sent when both requested and advertised"
            );
            core.send(&Frame::close(1, b"{}".to_vec()).encode()).await;
            core.expect_eof().await;
        });
        let mut p = params();
        p.size_control = request;
        let attach = opening(read, write, &p).await;
        assert_eq!(attach.size_control(), expected);
        let _ = timeout(T, attach.recv()).await.unwrap();
        drop(attach);
        joined(server).await;
    }
}

#[tokio::test]
async fn size_control_frames_decode_in_order_and_coexist_with_quiet_human_release() {
    let (mut core, read, write) = pair(16 * 1024);
    let (send_data_tx, send_data_rx) = oneshot::channel();
    let server = tokio::spawn(async move {
        let mut result = attach_result(1, minimal_terminal(), true, true);
        result["size_control"] = json!(true);
        result["quiet_human_release"] = json!(true);
        let req = core
            .serve_attach(
                ALL_METHODS,
                &["size_control", "quiet_human_release"],
                result,
            )
            .await;
        assert_eq!(req["params"]["size_control"], true);
        assert_eq!(req["params"]["quiet_human_release"], true);

        // Core -> viewer kind 7: ordered SIZE_CONTROL before DATA, using no credit.
        core.send(&Frame::size_control(1, 132, 42, true).encode())
            .await;
        send_data_rx.await.unwrap();
        core.send(&Frame::data(1, b"hello".to_vec()).encode()).await;
        core.send(&Frame::size_control(1, 90, 28, false).encode())
            .await;

        // Viewer -> core kind 7: quiet human release still arrives with kind 7.
        let release = timeout(T, core.read_frame()).await.unwrap();
        assert_eq!(release.channel, 1);
        assert_eq!(release.kind, Kind::QuietHumanRelease);
        assert_eq!(release.kind.to_u8(), 7);
        assert_eq!(release.payload, b"\x1b[97;1:3u");

        // Viewer -> core FACTS carrying optional `size`.
        let facts = timeout(T, core.read_frame()).await.unwrap();
        assert_eq!(facts.kind, Kind::Facts);
        let parsed: serde_json::Value = serde_json::from_slice(&facts.payload).unwrap();
        assert_eq!(parsed["size"]["cols"], 140);
        assert_eq!(parsed["size"]["rows"], 44);

        core.send(&Frame::close(1, b"{}".to_vec()).encode()).await;
        core.expect_eof().await;
    });

    let mut p = params();
    p.size_control = true;
    p.quiet_human_release = true;
    let attach = opening(read, write, &p).await;
    assert!(attach.size_control());
    assert!(attach.quiet_human_release());

    assert_eq!(
        timeout(T, attach.recv()).await.unwrap(),
        Some(Output::SizeControl {
            cols: 132,
            rows: 42,
            leads: true,
        })
    );
    assert_eq!(
        attach.unconsumed(),
        0,
        "SIZE_CONTROL consumes no DATA credit"
    );
    send_data_tx.send(()).unwrap();
    assert_eq!(
        timeout(T, attach.recv()).await.unwrap(),
        Some(Output::Data(b"hello".to_vec()))
    );
    assert_eq!(attach.unconsumed(), 5);
    assert_eq!(
        timeout(T, attach.recv()).await.unwrap(),
        Some(Output::SizeControl {
            cols: 90,
            rows: 28,
            leads: false,
        })
    );

    attach.send_release(b"\x1b[97;1:3u").await.unwrap();
    attach.drain_data().await.unwrap();
    attach
        .facts(&Display {
            size: Some(InitialSize {
                cols: 140,
                rows: 44,
            }),
            ..Display::default()
        })
        .await
        .unwrap();
    assert!(matches!(
        timeout(T, attach.recv()).await.unwrap(),
        Some(Output::Closed(_))
    ));
    drop(attach);
    joined(server).await;
}

#[tokio::test]
async fn malformed_size_control_fails_negotiated_stream_and_unnegotiated_passes_through() {
    // Negotiated: wrong payload length after install fails the stream.
    let (mut core, read, write) = pair(16 * 1024);
    let (installed_tx, installed_rx) = oneshot::channel();
    let server = tokio::spawn(async move {
        let mut result = attach_result(1, minimal_terminal(), true, true);
        result["size_control"] = json!(true);
        core.serve_attach(ALL_METHODS, &["size_control"], result)
            .await;
        installed_rx.await.unwrap();
        core.send(&Frame::new(1, Kind::SizeControl, b"bad".to_vec()).encode())
            .await;
        // Connection closes the offending channel/wire after the violation.
        let _ = core.drain_until_eof().await;
    });
    let mut p = params();
    p.size_control = true;
    let attach = opening(read, write, &p).await;
    installed_tx.send(()).unwrap();
    assert!(matches!(
        timeout(T, attach.recv()).await.unwrap(),
        Some(Output::Failed(_))
    ));
    drop(attach);
    joined(server).await;

    // Unnegotiated: inbound kind 7 surfaces as Output::Control untouched.
    let (mut core, read, write) = pair(16 * 1024);
    let server = tokio::spawn(async move {
        core.serve_attach(
            ALL_METHODS,
            &[],
            attach_result(1, minimal_terminal(), true, true),
        )
        .await;
        core.send(&Frame::new(1, Kind::SizeControl, b"raw".to_vec()).encode())
            .await;
        core.send(&Frame::close(1, b"{}".to_vec()).encode()).await;
        core.expect_eof().await;
    });
    let attach = opening(read, write, &params()).await;
    assert!(!attach.size_control());
    assert_eq!(
        timeout(T, attach.recv()).await.unwrap(),
        Some(Output::Control {
            channel: 1,
            kind: 7,
            payload: b"raw".to_vec(),
        })
    );
    let _ = timeout(T, attach.recv()).await.unwrap();
    drop(attach);
    joined(server).await;
}
