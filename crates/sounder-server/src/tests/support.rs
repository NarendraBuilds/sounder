//! Test harness: a fake [`DeckBackend`], a port-0 server in a temp dir and a pinning TLS
//! WebSocket client (tokio-tungstenite over tokio-rustls, ring provider).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde_json::{Value, json};
use sounder_model::deck::{ClientMsg, DeckState, ServerMsg};
use sounder_model::{DECK_PROTOCOL_VERSION, DeviceId};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

use futures_util::{SinkExt, StreamExt};

use crate::shared::Timeouts;
use crate::{DeckBackend, DeckServer, ServerConfig, cert_fingerprint};

/// How long a test waits for any single expected frame.
pub(crate) const RECV_TIMEOUT: Duration = Duration::from_secs(5);

/// Short protocol timers so the suite runs quickly.
pub(crate) fn test_timeouts() -> Timeouts {
    Timeouts {
        auth: Duration::from_millis(500),
        idle: Duration::from_secs(5),
        ping_interval: Duration::from_millis(100),
        close_grace: Duration::from_millis(300),
        shutdown_grace: Duration::from_secs(2),
        // Tests drive `watch_network` with a fake probe; the real one stays out of the way.
        network_poll: Duration::from_secs(600),
    }
}

/// One recorded `device_status` call.
pub(crate) type StatusCall = (String, bool, Option<u32>);

/// In-memory [`DeckBackend`] that records every call.
#[derive(Default)]
pub(crate) struct FakeBackend {
    devices: Mutex<HashMap<DeviceId, String>>,
    next_device: AtomicU32,
    /// `register_device` calls: (name, platform).
    pub registered: Mutex<Vec<(String, String)>>,
    /// `device_status` calls in delivery order.
    pub status: Mutex<Vec<StatusCall>>,
    /// `handle` calls.
    pub handled: Mutex<Vec<(DeviceId, ClientMsg)>>,
    /// Bumped by every `snapshot` call.
    pub snapshots: AtomicU32,
    /// When set, `snapshot` blocks until a value is sent (or the sender is dropped).
    pub snapshot_gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    /// Bumped by every `network_changed` call.
    pub network_changes: AtomicU32,
}

impl FakeBackend {
    /// Make the next `snapshot` call wait until the returned sender sends or is dropped.
    pub(crate) fn hold_snapshot(&self) -> std::sync::mpsc::Sender<()> {
        let (tx, rx) = std::sync::mpsc::channel();
        *self.snapshot_gate.lock() = Some(rx);
        tx
    }

    /// Pretend `device_id` was paired earlier with `token`.
    pub(crate) fn add_device(&self, device_id: &str, token: &str) {
        self.devices.lock().insert(device_id.to_owned(), token.to_owned());
    }

    /// Forget a device (what the app does on revoke).
    pub(crate) fn remove_device(&self, device_id: &str) {
        self.devices.lock().remove(device_id);
    }

    pub(crate) fn status_calls(&self) -> Vec<StatusCall> {
        self.status.lock().clone()
    }

    pub(crate) fn handled(&self) -> Vec<(DeviceId, ClientMsg)> {
        self.handled.lock().clone()
    }
}

/// The deck state the fake backend reports.
pub(crate) fn fake_state() -> DeckState {
    DeckState {
        fx_enabled: true,
        preset_id: "p_robot".into(),
        mic_muted: false,
        gate_open: true,
        soundboard_db: -3.0,
        voice_db: 0.0,
        monitor_db: -6.0,
        active_profile_id: Some("pr_valorant".into()),
        active_profile_name: Some("VALORANT".into()),
    }
}

impl DeckBackend for FakeBackend {
    fn verify_device(&self, device_id: &str, token: &str) -> bool {
        self.devices.lock().get(device_id).is_some_and(|t| t == token)
    }

    fn register_device(&self, name: &str, platform: &str) -> Result<(DeviceId, String), String> {
        self.registered.lock().push((name.to_owned(), platform.to_owned()));
        let n = self.next_device.fetch_add(1, Ordering::Relaxed);
        let (device_id, token) = (format!("d_paired{n}"), format!("token-{n}"));
        self.add_device(&device_id, &token);
        Ok((device_id, token))
    }

    fn device_status(&self, device_id: &str, connected: bool, rtt_ms: Option<u32>) {
        self.status.lock().push((device_id.to_owned(), connected, rtt_ms));
    }

    fn snapshot(&self) -> ServerMsg {
        let version = u64::from(self.snapshots.fetch_add(1, Ordering::Relaxed)) + 42;
        let gate = self.snapshot_gate.lock().take();
        if let Some(gate) = gate {
            let _ = gate.recv_timeout(RECV_TIMEOUT);
        }
        ServerMsg::LibrarySnapshot { version, clips: vec![], pages: vec![], presets: vec![], taxonomy: vec![] }
    }

    fn state(&self) -> DeckState {
        fake_state()
    }

    fn handle(&self, device_id: &str, msg: ClientMsg) -> Option<ServerMsg> {
        self.handled.lock().push((device_id.to_owned(), msg.clone()));
        match msg {
            ClientMsg::Query { request_id, .. } => {
                Some(ServerMsg::QueryResult { request_id, clip_ids: vec!["c_1".into(), "c_2".into()], total: 2 })
            }
            _ => None,
        }
    }

    fn network_changed(&self) {
        self.network_changes.fetch_add(1, Ordering::Relaxed);
    }
}

/// A running server on an ephemeral port.
pub(crate) struct TestServer {
    pub server: DeckServer,
    pub backend: Arc<FakeBackend>,
    pub port: u16,
    pub fingerprint: String,
    /// Keeps the data directory alive for the server's lifetime.
    _dir: tempfile::TempDir,
}

pub(crate) fn test_config(dir: &std::path::Path, port: u16) -> ServerConfig {
    ServerConfig {
        port,
        data_dir: dir.to_path_buf(),
        server_id: "srv_test".into(),
        server_name: "Test Rig".into(),
        app_version: "0.1.0-test".into(),
        advertise_mdns: false,
    }
}

impl TestServer {
    pub(crate) async fn start() -> Self {
        Self::start_with(test_timeouts()).await
    }

    pub(crate) async fn start_with(timeouts: Timeouts) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let backend = Arc::new(FakeBackend::default());
        let server = DeckServer::start_with(test_config(dir.path(), 0), backend.clone(), timeouts)
            .await
            .expect("server starts");
        let info = server.runtime_info();
        assert_ne!(info.port, 0, "actual port is reported");
        Self { server, backend, port: info.port, fingerprint: info.cert_sha256, _dir: dir }
    }

    /// Open a WebSocket (no messages sent yet).
    pub(crate) async fn connect(&self) -> Client {
        Client::connect(self.port, &self.fingerprint).await.expect("connect")
    }

    /// Connect a known device with `hello` and consume welcome/snapshot/state.
    pub(crate) async fn hello(&self, device_id: &str) -> Client {
        let token = format!("tok-{device_id}");
        self.backend.add_device(device_id, &token);
        let mut client = self.connect().await;
        client.send(hello_msg(device_id, &token)).await;
        assert_eq!(client.recv_ev().await, "welcome");
        assert_eq!(client.recv_ev().await, "librarySnapshot");
        assert_eq!(client.recv_ev().await, "state");
        client
    }

    /// Wait until `cond` holds for the recorded `device_status` calls.
    pub(crate) async fn wait_status(&self, what: &str, cond: impl Fn(&[StatusCall]) -> bool) {
        let backend = self.backend.clone();
        wait_until(what, || cond(&backend.status_calls())).await;
    }
}

/// Poll `cond` every 10 ms for up to [`RECV_TIMEOUT`].
pub(crate) async fn wait_until(what: &str, cond: impl Fn() -> bool) {
    let deadline = tokio::time::Instant::now() + RECV_TIMEOUT;
    while !cond() {
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

pub(crate) fn hello_msg(device_id: &str, token: &str) -> Value {
    json!({"op":"hello","deviceId":device_id,"token":token,"proto":DECK_PROTOCOL_VERSION,"appVersion":"1.0.0"})
}

pub(crate) fn pair_msg(code: &str) -> Value {
    json!({"op":"pair","pairingCode":code,"deviceName":"Pixel 8","platform":"android 15","proto":1,"appVersion":"1.0.0"})
}

/// What a client observed next.
#[derive(Debug)]
pub(crate) enum Event {
    /// A JSON text frame.
    Json(Value),
    /// A close frame (code, or `None` without a status code).
    Close(Option<u16>),
    /// The stream ended or failed without a close frame (the reason is shown by `Debug`).
    Gone(#[allow(dead_code)] String),
}

/// A pinning `wss://` client.
pub(crate) struct Client {
    ws: WebSocketStream<TlsStream<TcpStream>>,
}

impl Client {
    pub(crate) async fn connect(port: u16, fingerprint: &str) -> Result<Self, String> {
        let tls = tls_connect(port, fingerprint).await.map_err(|e| format!("tls: {e}"))?;
        let url = format!("wss://localhost:{port}/ws");
        let (ws, _response) =
            tokio_tungstenite::client_async_with_config(url, tls, None).await.map_err(|e| format!("ws: {e}"))?;
        Ok(Self { ws })
    }

    pub(crate) async fn send(&mut self, msg: Value) {
        self.send_text(&msg.to_string()).await;
    }

    pub(crate) async fn send_text(&mut self, text: &str) {
        self.ws.send(Message::text(text)).await.expect("send");
    }

    /// Next text/close event, skipping control frames (pings are answered automatically).
    async fn read_event(&mut self) -> Event {
        loop {
            match self.ws.next().await {
                Some(Ok(Message::Text(text))) => {
                    return Event::Json(serde_json::from_str(text.as_str()).expect("server sends JSON"));
                }
                Some(Ok(Message::Close(frame))) => return Event::Close(frame.map(|f| u16::from(f.code))),
                Some(Ok(_)) => {}
                Some(Err(e)) => return Event::Gone(e.to_string()),
                None => return Event::Gone("end of stream".into()),
            }
        }
    }

    /// [`Client::read_event`], panicking after [`RECV_TIMEOUT`].
    pub(crate) async fn next_event(&mut self) -> Event {
        tokio::time::timeout(RECV_TIMEOUT, self.read_event()).await.expect("timed out waiting for a frame")
    }

    /// Next JSON message; panics on close.
    pub(crate) async fn recv(&mut self) -> Value {
        match self.next_event().await {
            Event::Json(v) => v,
            other => panic!("expected a message, got {other:?}"),
        }
    }

    /// Next text frame without parsing it (control frames skipped).
    pub(crate) async fn recv_text(&mut self) -> String {
        let fut = async {
            loop {
                match self.ws.next().await {
                    Some(Ok(Message::Text(text))) => return text.as_str().to_owned(),
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => panic!("connection ended"),
                    Some(Ok(_)) => {}
                }
            }
        };
        tokio::time::timeout(RECV_TIMEOUT, fut).await.expect("timed out waiting for a frame")
    }

    /// Close from the client side and wait for the server's reply.
    pub(crate) async fn close(mut self) {
        let _ = self.ws.close(None).await;
        let _ = tokio::time::timeout(RECV_TIMEOUT, async { while let Some(Ok(_)) = self.ws.next().await {} }).await;
    }

    /// The `ev` of the next message.
    pub(crate) async fn recv_ev(&mut self) -> String {
        self.recv().await["ev"].as_str().unwrap_or_default().to_owned()
    }

    /// Expect a close frame with `code` next.
    pub(crate) async fn expect_close(&mut self, code: u16) {
        match self.next_event().await {
            Event::Close(Some(c)) => assert_eq!(c, code, "close code"),
            other => panic!("expected close {code}, got {other:?}"),
        }
    }

    /// Expect `error{code}` followed by a close with `close`.
    pub(crate) async fn expect_error_then_close(&mut self, error_code: &str, close: u16) -> Value {
        let err = self.recv().await;
        assert_eq!(err["ev"], "error", "{err}");
        assert_eq!(err["code"], error_code, "{err}");
        self.expect_close(close).await;
        err
    }

    /// Keep reading (and answering pings) for `wait`; returns the first event, if any arrived.
    pub(crate) async fn quiet_for(&mut self, wait: Duration) -> Option<Event> {
        tokio::time::timeout(wait, self.read_event()).await.ok()
    }

    /// Read every remaining frame until the connection ends; returns (text frames, final event).
    pub(crate) async fn drain(&mut self, limit: Duration) -> (usize, Option<Event>) {
        let mut texts = 0;
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            match tokio::time::timeout_at(deadline, self.ws.next()).await {
                Err(_) => return (texts, None),
                Ok(Some(Ok(Message::Text(_)))) => texts += 1,
                Ok(Some(Ok(Message::Close(frame)))) => {
                    return (texts, Some(Event::Close(frame.map(|f| u16::from(f.code)))));
                }
                Ok(Some(Ok(_))) => {}
                Ok(Some(Err(e))) => return (texts, Some(Event::Gone(e.to_string()))),
                Ok(None) => return (texts, Some(Event::Gone("end of stream".into()))),
            }
        }
    }
}

/// TLS to `127.0.0.1:port`, accepting only a leaf certificate whose SHA-256 is `fingerprint`.
pub(crate) async fn tls_connect(port: u16, fingerprint: &str) -> std::io::Result<TlsStream<TcpStream>> {
    let provider = crate::identity::crypto_provider();
    let verifier = Arc::new(PinnedCert { fingerprint: fingerprint.to_owned(), provider: provider.clone() });
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(std::io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let tcp = TcpStream::connect(("127.0.0.1", port)).await?;
    let name = ServerName::try_from("sounder.local").map_err(std::io::Error::other)?;
    TlsConnector::from(Arc::new(config)).connect(name, tcp).await
}

/// `GET /health` over TLS; returns (status code, JSON body).
pub(crate) async fn get_health(port: u16, fingerprint: &str) -> (u16, Value) {
    let mut tls = tls_connect(port, fingerprint).await.expect("tls");
    tls.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").await.expect("write");
    let mut raw = Vec::new();
    // The server may close without close_notify; whatever arrived is enough.
    let _ = tokio::time::timeout(RECV_TIMEOUT, tls.read_to_end(&mut raw)).await;
    let text = String::from_utf8(raw).expect("utf-8 response");
    let (head, body) = text.split_once("\r\n\r\n").expect("http response");
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).expect("status code");
    (status, serde_json::from_str(body).expect("json body"))
}

/// Certificate pinning the way the phone does it (PROTOCOL.md §2).
#[derive(Debug)]
struct PinnedCert {
    fingerprint: String,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinnedCert {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if cert_fingerprint(end_entity.as_ref()) == self.fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("certificate fingerprint mismatch".into()))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}
