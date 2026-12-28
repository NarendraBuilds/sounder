//! Transport, pinning and `hello` authentication (PROTOCOL.md §2, §4).

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::json;
use sounder_model::deck::{ServerMsg, close_code};

use super::support::{Client, TestServer, get_health, hello_msg, test_timeouts, tls_connect, wait_until};

#[tokio::test]
async fn health_reports_server_identity() {
    let t = TestServer::start().await;
    let (status, body) = get_health(t.port, &t.fingerprint).await;
    assert_eq!(status, 200);
    assert_eq!(body, json!({"ok": true, "proto": 1, "serverId": "srv_test", "name": "Test Rig"}));
    t.server.shutdown().await;
}

#[tokio::test]
async fn pinning_mismatch_is_refused() {
    let t = TestServer::start().await;
    let wrong = "00".repeat(32);
    assert!(tls_connect(t.port, &wrong).await.is_err(), "TLS must fail with the wrong pin");
    assert!(Client::connect(t.port, &wrong).await.is_err());
    // The right pin works.
    tls_connect(t.port, &t.fingerprint).await.expect("pinned connection");
    t.server.shutdown().await;
}

#[tokio::test]
async fn hello_gets_welcome_snapshot_state_in_order() {
    let t = TestServer::start().await;
    t.backend.add_device("d_1", "secret");
    let mut c = t.connect().await;
    c.send(hello_msg("d_1", "secret")).await;

    let welcome = c.recv().await;
    assert_eq!(
        welcome,
        json!({"ev":"welcome","serverId":"srv_test","serverName":"Test Rig","proto":1,"appVersion":"0.1.0-test","deviceId":"d_1"})
    );
    let snapshot = c.recv().await;
    assert_eq!(snapshot["ev"], "librarySnapshot");
    assert_eq!(snapshot["version"], 42);
    let state = c.recv().await;
    assert_eq!(state["ev"], "state");
    assert_eq!(state["presetId"], "p_robot");
    assert_eq!(state["activeProfileName"], "VALORANT");

    t.wait_status("connect reported", |calls| calls.first() == Some(&("d_1".into(), true, None))).await;
    assert!(t.server.runtime_info().connected.iter().any(|(d, _)| d == "d_1"));

    c.close().await;
    t.wait_status("disconnect reported", |calls| calls.iter().any(|c| c.0 == "d_1" && !c.1)).await;
    assert!(t.server.runtime_info().connected.is_empty());
    t.server.shutdown().await;
}

#[tokio::test]
async fn bad_token_closes_4401() {
    let t = TestServer::start().await;
    t.backend.add_device("d_1", "secret");
    let mut c = t.connect().await;
    c.send(hello_msg("d_1", "wrong")).await;
    c.expect_error_then_close("unauthorized", close_code::UNAUTHORIZED).await;

    let mut c = t.connect().await;
    c.send(hello_msg("d_unknown", "secret")).await;
    c.expect_error_then_close("unauthorized", close_code::UNAUTHORIZED).await;

    assert!(t.backend.status_calls().is_empty(), "rejected devices are never reported");
    t.server.shutdown().await;
}

#[tokio::test]
async fn silent_client_is_closed_4401_after_the_auth_timeout() {
    let timeouts = test_timeouts();
    let t = TestServer::start_with(timeouts).await;
    let started = Instant::now();
    let mut c = t.connect().await;
    c.expect_error_then_close("unauthorized", close_code::UNAUTHORIZED).await;
    let elapsed = started.elapsed();
    assert!(elapsed >= timeouts.auth - Duration::from_millis(50), "closed too early: {elapsed:?}");
    t.server.shutdown().await;
}

#[tokio::test]
async fn first_message_must_be_hello_or_pair() {
    let t = TestServer::start().await;
    let mut c = t.connect().await;
    c.send(json!({"op":"ping","ts":1})).await;
    c.expect_error_then_close("unauthorized", close_code::UNAUTHORIZED).await;

    let mut c = t.connect().await;
    c.send_text("garbage").await;
    c.expect_error_then_close("unauthorized", close_code::UNAUTHORIZED).await;

    // A v1 hello missing its token is a malformed request, but still not authenticated.
    let mut c = t.connect().await;
    c.send(json!({"op":"hello","deviceId":"d_1","proto":1})).await;
    c.expect_error_then_close("badRequest", close_code::UNAUTHORIZED).await;
    t.server.shutdown().await;
}

#[tokio::test]
async fn protocol_mismatch_closes_4426() {
    let t = TestServer::start().await;
    t.backend.add_device("d_1", "secret");
    let mut c = t.connect().await;
    c.send(json!({"op":"hello","deviceId":"d_1","token":"secret","proto":2,"appVersion":"9.0.0"})).await;
    let err = c.expect_error_then_close("protocolMismatch", close_code::PROTOCOL_MISMATCH).await;
    assert!(err["message"].as_str().is_some_and(|m| m.contains('2')), "{err}");

    // A future hello with a different shape is still recognised as a version mismatch.
    let mut c = t.connect().await;
    c.send(json!({"op":"hello","proto":3,"credentials":{"x":1}})).await;
    c.expect_error_then_close("protocolMismatch", close_code::PROTOCOL_MISMATCH).await;

    let mut c = t.connect().await;
    c.send(json!({"op":"pair","pairingCode":"ABCD2345","deviceName":"P","platform":"a","proto":0,"appVersion":"0"}))
        .await;
    c.expect_error_then_close("protocolMismatch", close_code::PROTOCOL_MISMATCH).await;
    t.server.shutdown().await;
}

#[tokio::test]
async fn same_device_may_hold_two_connections() {
    let t = TestServer::start().await;
    let a = t.hello("d_1").await;
    let mut b = t.hello("d_1").await;
    t.wait_status("one connect", |calls| calls.len() == 1).await;
    a.close().await;
    // Still connected through `b`: no disconnect yet.
    assert!(b.quiet_for(Duration::from_millis(200)).await.is_none());
    assert!(t.backend.status_calls().iter().all(|c| c.1));
    assert_eq!(t.server.runtime_info().connected.len(), 1);
    b.close().await;
    t.wait_status("disconnect after the last connection", |calls| calls.iter().any(|c| !c.1)).await;
    t.server.shutdown().await;
}

#[tokio::test]
async fn broadcasts_while_authenticating_follow_the_initial_frames() {
    let t = TestServer::start().await;
    t.backend.add_device("d_1", "secret");
    let gate = t.backend.hold_snapshot();
    let mut c = t.connect().await;
    c.send(hello_msg("d_1", "secret")).await;
    let backend = t.backend.clone();
    wait_until("snapshot being built", || backend.snapshots.load(Ordering::Relaxed) == 1).await;

    // A change made while the snapshot is built must still reach the phone, after the snapshot.
    t.server.broadcast(&ServerMsg::ShowPage { page_id: "favorites".into() });
    drop(gate);
    assert_eq!(c.recv_ev().await, "welcome");
    assert_eq!(c.recv_ev().await, "librarySnapshot");
    assert_eq!(c.recv_ev().await, "state");
    assert_eq!(c.recv().await, json!({"ev":"showPage","pageId":"favorites"}));
    assert!(c.quiet_for(Duration::from_millis(100)).await.is_none());
    t.server.shutdown().await;
}

#[tokio::test]
async fn device_revoked_while_authenticating_is_refused() {
    let t = TestServer::start().await;
    t.backend.add_device("d_1", "secret");
    let gate = t.backend.hold_snapshot();
    let mut c = t.connect().await;
    c.send(hello_msg("d_1", "secret")).await;
    let backend = t.backend.clone();
    // The token was accepted; the session is building its snapshot when the user revokes.
    wait_until("snapshot being built", || backend.snapshots.load(Ordering::Relaxed) == 1).await;
    t.backend.remove_device("d_1");
    t.server.disconnect_device("d_1", true);
    drop(gate);

    assert_eq!(c.recv().await, json!({"ev":"revoked"}));
    c.expect_close(close_code::REVOKED).await;
    assert!(t.server.runtime_info().connected.is_empty());
    assert!(t.backend.status_calls().iter().all(|call| call.0 != "d_1"), "never reported connected");
    t.server.shutdown().await;
}
