//! Pairing over the wire (PROTOCOL.md §3).

use std::time::Duration;

use sounder_model::deck::close_code;

use super::support::{TestServer, hello_msg, pair_msg};
use crate::pairing::{CODE_ALPHABET, CODE_LEN, MAX_FAILED_ATTEMPTS};
use crate::shared::now_ms;

#[tokio::test]
async fn pairing_info_describes_the_server() {
    let t = TestServer::start().await;
    assert!(!t.server.is_pairing());
    let before = now_ms();
    let info = t.server.begin_pairing(Duration::from_secs(300));
    assert!(t.server.is_pairing());

    assert_eq!(info.code.len(), CODE_LEN);
    assert!(info.code.bytes().all(|b| CODE_ALPHABET.contains(&b)));
    assert_eq!(info.port, t.port);
    assert!(info.uri.starts_with("sounder://pair?v=1&h="), "{}", info.uri);
    assert!(info.uri.contains(&format!("&p={}&c={}&fp={}&id=srv_test&n=Test%20Rig", t.port, info.code, t.fingerprint)));
    assert!(info.qr_svg.contains("<svg"));
    assert_eq!(info.fingerprint_short, format!("{} {}", &t.fingerprint[..4], &t.fingerprint[4..8]).to_uppercase());
    assert!(info.expires_at >= before + 300_000 && info.expires_at <= now_ms() + 300_000);

    // A new window replaces the old code.
    let again = t.server.begin_pairing(Duration::from_secs(300));
    assert_ne!(again.code, info.code);
    t.server.cancel_pairing();
    assert!(!t.server.is_pairing());
    t.server.shutdown().await;
}

#[tokio::test]
async fn pairing_succeeds_once_then_hello_works() {
    let t = TestServer::start().await;
    let info = t.server.begin_pairing(Duration::from_secs(60));

    let mut c = t.connect().await;
    c.send(pair_msg(&info.code)).await;
    let paired = c.recv().await;
    assert_eq!(paired["ev"], "paired");
    assert_eq!(paired["serverId"], "srv_test");
    assert_eq!(paired["serverName"], "Test Rig");
    let device_id = paired["deviceId"].as_str().expect("deviceId").to_owned();
    let token = paired["token"].as_str().expect("token").to_owned();
    let welcome = c.recv().await;
    assert_eq!(welcome["ev"], "welcome");
    assert_eq!(welcome["deviceId"], device_id.as_str());
    assert_eq!(c.recv_ev().await, "librarySnapshot");
    assert_eq!(c.recv_ev().await, "state");
    assert_eq!(*t.backend.registered.lock(), [("Pixel 8".to_owned(), "android 15".to_owned())]);
    assert!(!t.server.is_pairing(), "the code is single use");
    t.wait_status("paired device connected", |calls| calls.iter().any(|c| c.0 == device_id && c.1)).await;
    c.close().await;

    // The code cannot be used again.
    let mut again = t.connect().await;
    again.send(pair_msg(&info.code)).await;
    again.expect_error_then_close("invalidPairingCode", close_code::UNAUTHORIZED).await;

    // The stored credentials work with hello.
    let mut c = t.connect().await;
    c.send(hello_msg(&device_id, &token)).await;
    let welcome = c.recv().await;
    assert_eq!(welcome["ev"], "welcome");
    assert_eq!(welcome["deviceId"], device_id.as_str());
    assert_eq!(c.recv_ev().await, "librarySnapshot");
    assert_eq!(c.recv_ev().await, "state");
    t.server.shutdown().await;
}

#[tokio::test]
async fn code_is_accepted_in_lower_case() {
    let t = TestServer::start().await;
    let info = t.server.begin_pairing(Duration::from_secs(60));
    let mut c = t.connect().await;
    c.send(pair_msg(&info.code.to_lowercase())).await;
    assert_eq!(c.recv_ev().await, "paired");
    t.server.shutdown().await;
}

#[tokio::test]
async fn wrong_code_closes_4401() {
    let t = TestServer::start().await;
    let info = t.server.begin_pairing(Duration::from_secs(60));
    let wrong = if info.code == "ZZZZZZZZ" { "YYYYYYYY" } else { "ZZZZZZZZ" };
    let mut c = t.connect().await;
    c.send(pair_msg(wrong)).await;
    c.expect_error_then_close("invalidPairingCode", close_code::UNAUTHORIZED).await;
    assert!(t.server.is_pairing(), "one wrong attempt keeps the window open");
    assert!(t.backend.registered.lock().is_empty());
    t.server.shutdown().await;
}

#[tokio::test]
async fn no_open_window_is_an_invalid_code() {
    let t = TestServer::start().await;
    let mut c = t.connect().await;
    c.send(pair_msg("ABCD2345")).await;
    c.expect_error_then_close("invalidPairingCode", close_code::UNAUTHORIZED).await;
    t.server.shutdown().await;
}

#[tokio::test]
async fn expired_code_closes_4401() {
    let t = TestServer::start().await;
    let info = t.server.begin_pairing(Duration::from_millis(50));
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(!t.server.is_pairing());
    let mut c = t.connect().await;
    c.send(pair_msg(&info.code)).await;
    c.expect_error_then_close("pairingExpired", close_code::UNAUTHORIZED).await;
    assert!(t.backend.registered.lock().is_empty());
    t.server.shutdown().await;
}

#[tokio::test]
async fn brute_force_cancels_the_window() {
    let t = TestServer::start().await;
    let info = t.server.begin_pairing(Duration::from_secs(60));
    let wrong = if info.code == "ZZZZZZZZ" { "YYYYYYYY" } else { "ZZZZZZZZ" };
    for attempt in 1..=MAX_FAILED_ATTEMPTS {
        let mut c = t.connect().await;
        c.send(pair_msg(wrong)).await;
        c.expect_error_then_close("invalidPairingCode", close_code::UNAUTHORIZED).await;
        assert_eq!(t.server.is_pairing(), attempt < MAX_FAILED_ATTEMPTS, "after attempt {attempt}");
    }
    // Even the right code is refused now.
    let mut c = t.connect().await;
    c.send(pair_msg(&info.code)).await;
    c.expect_error_then_close("invalidPairingCode", close_code::UNAUTHORIZED).await;
    assert!(t.backend.registered.lock().is_empty());
    t.server.shutdown().await;
}
