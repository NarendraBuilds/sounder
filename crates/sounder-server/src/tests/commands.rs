//! Authenticated commands (PROTOCOL.md §4 "Commands").

use std::time::Duration;

use serde_json::json;
use sounder_model::deck::{ClientMsg, VolumeTarget};

use super::support::{TestServer, wait_until};
use crate::shared::now_ms;

#[tokio::test]
async fn ping_is_answered_with_pong() {
    let t = TestServer::start().await;
    let mut c = t.hello("d_1").await;
    let before = now_ms();
    c.send(json!({"op":"ping","ts":123})).await;
    let pong = c.recv().await;
    assert_eq!(pong["ev"], "pong");
    assert_eq!(pong["ts"], 123);
    let server_ts = pong["serverTs"].as_i64().expect("serverTs");
    assert!(server_ts >= before && server_ts <= now_ms());
    assert!(t.backend.handled().is_empty(), "ping is handled by the server");
    t.server.shutdown().await;
}

#[tokio::test]
async fn commands_reach_the_backend_with_the_device_id() {
    let t = TestServer::start().await;
    let mut c = t.hello("d_1").await;
    c.send(json!({"op":"play","clipId":"c_9"})).await;
    c.send(json!({"op":"setVolume","target":"voice","db":-4.5})).await;
    c.send(json!({"op":"panic"})).await;
    let backend = t.backend.clone();
    wait_until("three commands handled", || backend.handled().len() == 3).await;
    assert_eq!(
        t.backend.handled(),
        [
            ("d_1".to_owned(), ClientMsg::Play { clip_id: "c_9".into() }),
            ("d_1".to_owned(), ClientMsg::SetVolume { target: VolumeTarget::Voice, db: -4.5 }),
            ("d_1".to_owned(), ClientMsg::Panic),
        ]
    );
    // `handle` returned None for these: nothing is sent back.
    assert!(c.quiet_for(Duration::from_millis(150)).await.is_none());
    t.server.shutdown().await;
}

#[tokio::test]
async fn query_gets_its_result() {
    let t = TestServer::start().await;
    let mut c = t.hello("d_1").await;
    c.send(json!({"op":"query","requestId":"r1","query":{"text":"airhorn"}})).await;
    let result = c.recv().await;
    assert_eq!(result, json!({"ev":"queryResult","requestId":"r1","clipIds":["c_1","c_2"],"total":2}));
    match &t.backend.handled()[0] {
        (device, ClientMsg::Query { query, .. }) => {
            assert_eq!(device, "d_1");
            assert_eq!(query.text.as_deref(), Some("airhorn"));
        }
        other => panic!("{other:?}"),
    }
    t.server.shutdown().await;
}

#[tokio::test]
async fn preview_is_forwarded() {
    let t = TestServer::start().await;
    let mut c = t.hello("d_1").await;
    c.send(json!({"op":"preview","requestId":"p1","clipId":"c_3"})).await;
    c.send(json!({"op":"preview","requestId":"p2","clipId":"c_4"})).await;
    c.send(json!({"op":"preview","requestId":"p3","clipId":"c_5"})).await;
    let backend = t.backend.clone();
    wait_until("previews handled", || backend.handled().len() == 3).await;
    t.server.shutdown().await;
}

#[tokio::test]
async fn request_snapshot_is_answered_by_the_server() {
    let t = TestServer::start().await;
    let mut c = t.hello("d_1").await;
    c.send(json!({"op":"requestSnapshot"})).await;
    let snapshot = c.recv().await;
    assert_eq!(snapshot["ev"], "librarySnapshot");
    assert_eq!(snapshot["version"], 43, "a fresh snapshot");
    assert!(t.backend.handled().is_empty());
    t.server.shutdown().await;
}

#[tokio::test]
async fn unknown_op_is_a_bad_request_and_the_connection_stays_open() {
    let t = TestServer::start().await;
    let mut c = t.hello("d_1").await;
    c.send(json!({"op":"teleport","requestId":"r7"})).await;
    let err = c.recv().await;
    assert_eq!(err["ev"], "error");
    assert_eq!(err["code"], "badRequest");
    assert_eq!(err["requestId"], "r7");

    c.send(json!({"op":"play"})).await;
    let err = c.recv().await;
    assert_eq!(err["code"], "badRequest", "missing clipId");

    c.send_text("{not json").await;
    assert_eq!(c.recv().await["code"], "badRequest");

    c.send(json!({"op":"hello","deviceId":"d_1","token":"tok-d_1","proto":1,"appVersion":"1"})).await;
    assert_eq!(c.recv().await["code"], "badRequest", "already authenticated");

    c.send(json!({"op":"ping","ts":5})).await;
    assert_eq!(c.recv_ev().await, "pong");
    assert!(t.backend.handled().is_empty());
    t.server.shutdown().await;
}

#[tokio::test]
async fn rtt_is_measured_and_reported() {
    let t = TestServer::start().await;
    let mut c = t.hello("d_1").await;
    // Reading lets the client answer the server's pings.
    assert!(c.quiet_for(Duration::from_millis(400)).await.is_none());
    t.wait_status("rtt reported", |calls| calls.iter().any(|c| c.0 == "d_1" && c.1 && c.2.is_some())).await;
    let info = t.server.runtime_info();
    let (_, rtt) = info.connected.iter().find(|(d, _)| d == "d_1").expect("connected");
    assert!(rtt.is_some_and(|ms| ms < 1000), "{rtt:?}");
    t.server.shutdown().await;
}
