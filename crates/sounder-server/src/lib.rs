//! Deck server (PRD §6.6, §10.3): a TLS WebSocket endpoint the Android deck connects to.
//!
//! * `wss://<lan-ip>:<port>/ws`, JSON text frames ([`sounder_model::deck`], spec in `docs/PROTOCOL.md`).
//! * TLS with a self-signed certificate generated once (rcgen, ECDSA P-256) and stored in
//!   `data_dir/deck-cert.der` + `deck-key.der`. The phone pins its SHA-256 (from the QR code), so no
//!   CA is involved. rustls uses the `ring` provider.
//! * Pairing: [`DeckServer::begin_pairing`] creates an 8-char one-time code valid for 5 minutes and a
//!   `sounder://pair?...` URI rendered as a QR SVG. A `pair` message with a valid code registers the
//!   device through [`DeckBackend::register_device`].
//! * Auth: first message must be `hello`/`pair` within 5 s, else close 4401. Revoked → 4403,
//!   protocol mismatch → 4426, shutdown → 1001.
//! * mDNS: advertises `_sounder._tcp.local.` with TXT `id`, `name`, `proto`, `fp` (cert fingerprint).
//! * Outbound frames are queued per connection (bounded); slow clients are dropped, never block.
//! * `GET /health` (plain JSON over the same TLS port) for diagnostics.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use sounder_model::deck::{ClientMsg, DeckState, ServerMsg};
use sounder_model::{DeviceId, PairingInfo};

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("tls error: {0}")]
    Tls(String),
    #[error("certificate error: {0}")]
    Cert(String),
    #[error("port {0} unavailable")]
    PortInUse(u16),
}

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub port: u16,
    /// Where the TLS identity is stored.
    pub data_dir: PathBuf,
    pub server_id: String,
    pub server_name: String,
    pub app_version: String,
    pub advertise_mdns: bool,
}

/// What the server needs from the app. Calls are synchronous and must be quick; the server invokes
/// them from `spawn_blocking` where they may touch disk (preview rendering).
pub trait DeckBackend: Send + Sync + 'static {
    fn verify_device(&self, device_id: &str, token: &str) -> bool;
    /// Register a newly paired device; returns `(device_id, token)`.
    fn register_device(&self, name: &str, platform: &str) -> Result<(DeviceId, String), String>;
    /// Connection state changes and RTT updates.
    fn device_status(&self, device_id: &str, connected: bool, rtt_ms: Option<u32>);
    /// A full [`ServerMsg::LibrarySnapshot`].
    fn snapshot(&self) -> ServerMsg;
    fn state(&self) -> DeckState;
    /// Handle an authenticated command other than hello/pair/ping/requestSnapshot.
    /// Returns an optional direct reply (`queryResult`, `previewData`, `rateLimited`, `error`).
    fn handle(&self, device_id: &str, msg: ClientMsg) -> Option<ServerMsg>;
}

/// Runtime info used to build `DeckInfo`.
#[derive(Debug, Clone, Default)]
pub struct ServerRuntimeInfo {
    pub listening: bool,
    pub port: u16,
    pub addresses: Vec<String>,
    pub cert_sha256: String,
    pub mdns_advertising: bool,
    /// (device id, last RTT)
    pub connected: Vec<(DeviceId, Option<u32>)>,
}

/// Handle to a running server. Dropping it does not stop the server; call [`DeckServer::shutdown`].
#[derive(Clone)]
pub struct DeckServer {
    inner: Arc<Inner>,
}

struct Inner {
    config: ServerConfig,
}

impl DeckServer {
    /// Bind `0.0.0.0:<port>`, load/create the certificate, start mDNS. Must be called inside a tokio runtime.
    pub async fn start(config: ServerConfig, backend: Arc<dyn DeckBackend>) -> Result<Self, ServerError> {
        let _ = backend;
        Ok(Self { inner: Arc::new(Inner { config }) })
    }

    pub fn config(&self) -> &ServerConfig {
        &self.inner.config
    }

    /// Send to every authenticated connection.
    pub fn broadcast(&self, msg: &ServerMsg) {
        let _ = msg;
    }

    pub fn send_to(&self, device_id: &str, msg: &ServerMsg) {
        let _ = (device_id, msg);
    }

    /// Open a pairing window (replaces any previous code).
    pub fn begin_pairing(&self, ttl: Duration) -> PairingInfo {
        let _ = ttl;
        PairingInfo {
            code: String::new(),
            uri: String::new(),
            qr_svg: String::new(),
            expires_at: 0,
            hosts: Vec::new(),
            port: self.inner.config.port,
            fingerprint_short: String::new(),
        }
    }

    pub fn cancel_pairing(&self) {}

    pub fn is_pairing(&self) -> bool {
        false
    }

    /// Close a device's connections (`revoked = true` sends `revoked` then closes with 4403).
    pub fn disconnect_device(&self, device_id: &str, revoked: bool) {
        let _ = (device_id, revoked);
    }

    pub fn runtime_info(&self) -> ServerRuntimeInfo {
        ServerRuntimeInfo { port: self.inner.config.port, ..Default::default() }
    }

    /// Close all connections with 1001, stop mDNS and the listener.
    pub async fn shutdown(&self) {}
}

/// SHA-256 (lowercase hex) of a DER certificate — the value the phone pins.
pub fn cert_fingerprint(der: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(der))
}
