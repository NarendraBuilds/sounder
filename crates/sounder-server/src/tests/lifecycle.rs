//! Broadcasts, revocation, back-pressure, timeouts, shutdown and identity persistence.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::json;
use sounder_model::deck::{ServerMsg, close_code};

use super::support::{Client, Event, FakeBackend, TestServer, test_config, test_timeouts, wait_until};
use crate::identity::{CERT_FILE, KEY_FILE};
use crate::registry::{CLOSE_NORMAL, CLOSE_POLICY};
use crate::shared::{NetworkInfo, Timeouts};
use crate::{DeckServer, ServerError};

fn show_page(page: &str) -> ServerMsg {
    ServerMsg::ShowPage { page_id: page.to_owned() }
}

#[tokio::test]
async fn broadcast_reaches_authenticated_clients_only() {
    let t = TestServer::start().await;
    let mut a = t.hello("d_a").await;
    let mut b = t.hello("d_b").await;
    let mut anonymous = t.connect().await;

    t.server.broadcast(&show_page("favorites"));
    for c in [&mut a, &mut b] {
        assert_eq!(c.recv().await, json!({"ev":"showPage","pageId":"favorites"}));
    }
    // The unauthenticated client only ever sees its auth-timeout error.
    let first = anonymous.recv().await;
    assert_eq!(first["ev"], "error", "{first}");
    assert_eq!(first["code"], "unauthorized");
    anonymous.expect_close(close_code::UNAUTHORIZED).await;
    t.server.shutdown().await;
}

#[tokio::test]
async fn send_to_targets_one_device() {
    let t = TestServer::start().await;
    let mut a = t.hello("d_a").await;
    let mut b = t.hello("d_b").await;
    t.server.send_to("d_b", &show_page("p2"));
    assert_eq!(b.recv().await["pageId"], "p2");
    assert!(a.quiet_for(Duration::from_millis(150)).await.is_none());
    t.server.send_to("d_nobody", &show_page("p3"));
    assert!(b.quiet_for(Duration::from_millis(100)).await.is_none());
    t.server.shutdown().await;
}

#[tokio::test]
async fn revoke_sends_revoked_then_closes_4403() {
    let t = TestServer::start().await;
    let mut a = t.hello("d_a").await;
    let mut other = t.hello("d_other").await;
    t.backend.remove_device("d_a");
    t.server.disconnect_device("d_a", true);
    assert_eq!(a.recv().await, json!({"ev":"revoked"}));
    a.expect_close(close_code::REVOKED).await;
    t.wait_status("revoked device disconnected", |calls| calls.iter().any(|c| c.0 == "d_a" && !c.1)).await;
    assert!(t.server.runtime_info().connected.iter().all(|(d, _)| d != "d_a"));
    // Other devices are untouched.
    assert!(other.quiet_for(Duration::from_millis(100)).await.is_none());
    // The revoked credentials no longer work.
    let mut again = t.connect().await;
    again.send(super::support::hello_msg("d_a", "tok-d_a")).await;
    again.expect_error_then_close("unauthorized", close_code::UNAUTHORIZED).await;
    t.server.shutdown().await;
}

#[tokio::test]
async fn disconnect_without_revoke_closes_normally() {
    let t = TestServer::start().await;
    let mut a = t.hello("d_a").await;
    t.server.disconnect_device("d_a", false);
    a.expect_close(CLOSE_NORMAL).await;
    t.server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slow_consumer_does_not_block_broadcasts() {
    const BURSTS: usize = 32;
    const PER_BURST: usize = 64;
    let t = TestServer::start().await;
    let mut fast = t.hello("d_fast").await;
    // Authenticated, then never reads again.
    let mut slow = t.hello("d_slow").await;
    let msg = show_page(&"x".repeat(32 * 1024));

    for _ in 0..BURSTS {
        let started = Instant::now();
        for _ in 0..PER_BURST {
            t.server.broadcast(&msg);
        }
        let took = started.elapsed();
        assert!(took < Duration::from_millis(500), "broadcast blocked for {took:?}");
        // The fast client keeps up, so only the slow one can overflow its queue.
        for _ in 0..PER_BURST {
            assert!(fast.recv_text().await.starts_with(r#"{"ev":"showPage""#));
        }
    }
    let server = t.server.clone();
    wait_until("slow client dropped", || server.runtime_info().connected.iter().all(|(d, _)| d != "d_slow")).await;
    assert!(t.server.runtime_info().connected.iter().any(|(d, _)| d == "d_fast"));
    t.wait_status("slow client reported gone", |calls| calls.iter().any(|c| c.0 == "d_slow" && !c.1)).await;

    // The fast client is unaffected.
    fast.send(json!({"op":"ping","ts":1})).await;
    assert_eq!(fast.recv_ev().await, "pong");

    let (received, end) = slow.drain(Duration::from_secs(10)).await;
    assert!(received < BURSTS * PER_BURST, "slow client got everything ({received})");
    assert!(matches!(end, Some(Event::Close(Some(CLOSE_POLICY)) | Event::Gone(_))), "{end:?}");
    t.server.shutdown().await;
}

#[tokio::test]
async fn idle_connection_is_dropped() {
    // Long ping interval so the server's own pings do not count as client activity.
    let timeouts = Timeouts { idle: Duration::from_millis(400), ping_interval: Duration::from_secs(60), ..test_timeouts() };
    let t = TestServer::start_with(timeouts).await;
    let mut c = t.hello("d_1").await;
    let started = Instant::now();
    c.expect_close(CLOSE_NORMAL).await;
    assert!(started.elapsed() >= Duration::from_millis(300), "{:?}", started.elapsed());
    t.wait_status("idle device disconnected", |calls| calls.iter().any(|c| c.0 == "d_1" && !c.1)).await;

    // Pings keep a connection alive.
    let mut c = t.hello("d_2").await;
    for ts in 0..6 {
        tokio::time::sleep(Duration::from_millis(150)).await;
        c.send(json!({"op":"ping","ts":ts})).await;
        assert_eq!(c.recv_ev().await, "pong");
    }
    t.server.shutdown().await;
}

#[tokio::test]
async fn shutdown_closes_everything_with_1001() {
    let t = TestServer::start().await;
    let mut a = t.hello("d_a").await;
    let mut anonymous = t.connect().await;
    t.server.begin_pairing(Duration::from_secs(60));

    t.server.shutdown().await;
    a.expect_close(close_code::GOING_AWAY).await;
    anonymous.expect_close(close_code::GOING_AWAY).await;

    let info = t.server.runtime_info();
    assert!(!info.listening);
    assert!(info.connected.is_empty());
    assert!(!t.server.is_pairing());
    assert!(Client::connect(t.port, &t.fingerprint).await.is_err(), "listener is closed");
    t.wait_status("disconnect reported", |calls| calls.iter().any(|c| c.0 == "d_a" && !c.1)).await;
    // Idempotent.
    t.server.shutdown().await;
}

#[tokio::test]
async fn certificate_is_persisted_and_reused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let backend = Arc::new(FakeBackend::default());
    let first = DeckServer::start_with(test_config(dir.path(), 0), backend.clone(), test_timeouts())
        .await
        .expect("first start");
    let fingerprint = first.runtime_info().cert_sha256;
    assert_eq!(fingerprint.len(), 64);
    assert!(dir.path().join(CERT_FILE).is_file() && dir.path().join(KEY_FILE).is_file());
    first.shutdown().await;

    let second =
        DeckServer::start_with(test_config(dir.path(), 0), backend, test_timeouts()).await.expect("second start");
    let info = second.runtime_info();
    assert_eq!(info.cert_sha256, fingerprint, "same identity after restart");
    // The phone's stored pin still works.
    Client::connect(info.port, &fingerprint).await.expect("pinned reconnect");
    second.shutdown().await;
}

#[tokio::test]
async fn port_in_use_is_reported() {
    let t = TestServer::start().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let result = DeckServer::start(test_config(dir.path(), t.port), Arc::new(FakeBackend::default())).await;
    match result {
        Err(ServerError::PortInUse(port)) => assert_eq!(port, t.port),
        Err(other) => panic!("unexpected error {other}"),
        Ok(_) => panic!("second server bound the same port"),
    }
    assert_eq!(t.server.config().port, 0, "config keeps the requested port");
    t.server.shutdown().await;
}

#[tokio::test]
async fn runtime_info_reports_the_listener() {
    let t = TestServer::start().await;
    let info = t.server.runtime_info();
    assert!(info.listening);
    assert_eq!(info.port, t.port);
    assert_eq!(info.cert_sha256, t.fingerprint);
    assert!(!info.mdns_advertising, "mDNS disabled in tests");
    assert!(info.connected.is_empty());
    t.server.shutdown().await;
}

#[tokio::test]
async fn network_changes_are_picked_up() {
    let t = TestServer::start().await;
    let network = Arc::new(parking_lot::Mutex::new(NetworkInfo {
        addresses: vec!["192.168.77.20".into()],
        public_network: Some(true),
    }));
    let probe = {
        let network = network.clone();
        move || network.lock().clone()
    };
    let watcher =
        tokio::spawn(crate::watch_network(Arc::downgrade(&t.server.inner.shared), Duration::from_millis(20), probe));
    let backend = t.backend.clone();
    let changes = || backend.network_changes.load(Ordering::Relaxed);

    wait_until("first change reported", || changes() == 1).await;
    let info = t.server.runtime_info();
    assert_eq!(info.addresses, ["192.168.77.20"]);
    assert_eq!(info.public_network, Some(true));
    // The pairing QR code lists the current addresses.
    assert_eq!(t.server.begin_pairing(Duration::from_secs(60)).hosts, ["192.168.77.20"]);

    // Unchanged readings are not reported.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(changes(), 1);

    // DHCP renewal on another address; the network is made Private.
    *network.lock() = NetworkInfo { addresses: vec!["192.168.77.31".into()], public_network: Some(false) };
    wait_until("second change reported", || changes() == 2).await;
    let info = t.server.runtime_info();
    assert_eq!(info.addresses, ["192.168.77.31"]);
    assert_eq!(info.public_network, Some(false));
    watcher.abort();
    t.server.shutdown().await;
}

/// Uses real multicast networking.
#[tokio::test]
#[ignore = "uses the network (mDNS multicast)"]
async fn mdns_advertising_starts_and_stops() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut config = test_config(dir.path(), 0);
    config.advertise_mdns = true;
    let server = DeckServer::start_with(config, Arc::new(FakeBackend::default()), test_timeouts()).await.expect("start");
    assert!(server.runtime_info().mdns_advertising);
    server.shutdown().await;
    assert!(!server.runtime_info().mdns_advertising);
}
