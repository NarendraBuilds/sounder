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
//! * mDNS: advertises `_sounder._tcp.local.` with TXT `id`, `name`, `proto`, `fp` (cert fingerprint),
//!   on the current addresses of the physical LAN adapters (they follow DHCP and network changes).
//! * The LAN addresses and the Windows network profile are read again every 5 s; changes are
//!   reported through [`DeckBackend::network_changed`].
//! * Outbound frames are queued per connection (bounded); slow clients are dropped, never block.
//! * `GET /health` (plain JSON over the same TLS port) for diagnostics.
//!
//! Other behaviour worth knowing when integrating:
//!
//! * All [`DeckBackend`] methods run on tokio's blocking pool, never on the async workers.
//!   Commands of one connection are handled in order (`preview` may run concurrently).
//! * [`DeckBackend::device_status`] is called with `connected = true` when a device's first
//!   connection authenticates, with `connected = true, rtt_ms = Some(..)` for each RTT measurement
//!   (server WebSocket pings every 5 s), and with `connected = false` when its last connection goes.
//!   Calls are delivered in order from a single queue.
//! * Idle connections (no frame for 15 s) and [`DeckServer::disconnect_device`] with
//!   `revoked = false` close with 1000; a full outbound queue closes with 1008; more than 64
//!   simultaneous connections are refused with 1013.
//! * Broadcasts made while a connection is authenticating are delivered after its `welcome`,
//!   snapshot and `state`. A device revoked with [`DeckServer::disconnect_device`] can't
//!   authenticate again, even with a `hello` whose token was checked just before.
//! * When a connection closes with clips still pressed on it (`play` without `release`/`stop`),
//!   [`DeckBackend::release_pressed`] is called, so a hold-to-play clip doesn't keep playing.

mod identity;
mod mdns;
mod pairing;
mod protocol;
mod registry;
mod routes;
mod session;
mod shared;
mod status;

#[cfg(test)]
mod tests;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use parking_lot::{Mutex, RwLock};
use sounder_model::deck::{ClientMsg, DeckState, ServerMsg, close_code};
use sounder_model::{ClipId, DeviceId, PairingInfo};
use tokio::task::JoinHandle;

use crate::mdns::{Advertisement, MdnsAdvertiser};
use crate::pairing::{Pairing, PairingDetails};
use crate::registry::{CLOSE_NORMAL, Registry};
use crate::shared::{NetworkInfo, Shared, Timeouts, now_ms};
use crate::status::StatusReporter;

/// Why the server could not start.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    /// Filesystem or socket error.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// The TLS configuration could not be built.
    #[error("tls error: {0}")]
    Tls(String),
    /// The certificate could not be generated or loaded.
    #[error("certificate error: {0}")]
    Cert(String),
    /// The port is taken by another process (or not permitted).
    #[error("port {0} unavailable")]
    PortInUse(u16),
}

/// Server settings.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// TCP port to listen on (`0` = any free port; see [`ServerRuntimeInfo::port`]).
    pub port: u16,
    /// Where the TLS identity is stored.
    pub data_dir: PathBuf,
    /// Server id (`srv_…`), sent in `welcome`/`paired`, the QR code and mDNS.
    pub server_id: String,
    /// Human-readable server name (mDNS instance name, `welcome`).
    pub server_name: String,
    /// Desktop app version, sent in `welcome`.
    pub app_version: String,
    /// Advertise the server over mDNS.
    pub advertise_mdns: bool,
}

/// A clip a closed connection pressed (`play`) and never released or stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PressedClip {
    pub clip_id: ClipId,
    /// When the server finished handling that `play` (after [`DeckBackend::handle`] returned), so
    /// any hold the press started began at or before this instant.
    pub handled_at: std::time::Instant,
}

/// What the server needs from the app. Calls are synchronous and must be quick; the server invokes
/// them from `spawn_blocking` where they may touch disk (preview rendering).
pub trait DeckBackend: Send + Sync + 'static {
    /// Whether `token` is the current token of the paired device `device_id`.
    fn verify_device(&self, device_id: &str, token: &str) -> bool;
    /// Register a newly paired device; returns `(device_id, token)`.
    fn register_device(&self, name: &str, platform: &str) -> Result<(DeviceId, String), String>;
    /// Connection state changes and RTT updates.
    fn device_status(&self, device_id: &str, connected: bool, rtt_ms: Option<u32>);
    /// A full [`ServerMsg::LibrarySnapshot`].
    fn snapshot(&self) -> ServerMsg;
    /// The current deck state (sent after `welcome` and the snapshot).
    fn state(&self) -> DeckState;
    /// Handle an authenticated command other than hello/pair/ping/requestSnapshot.
    /// Returns an optional direct reply (`queryResult`, `previewData`, `rateLimited`, `error`).
    fn handle(&self, device_id: &str, msg: ClientMsg) -> Option<ServerMsg>;
    /// A connection of `device_id` closed while `pressed` clips were still pressed on it (`play`
    /// without a later `release`/`stop`), e.g. Wi-Fi dropped while a finger was on a
    /// hold-to-play tile. Implementations should leave a clip alone if it was pressed again
    /// (by another connection or trigger) after [`PressedClip::handled_at`]. The default handles a
    /// `release` for each.
    fn release_pressed(&self, device_id: &str, pressed: Vec<PressedClip>) {
        for clip in pressed {
            let _ = self.handle(device_id, ClientMsg::Release { clip_id: clip.clip_id });
        }
    }
    /// The LAN addresses or the network profile changed ([`DeckServer::runtime_info`] has the
    /// new values).
    fn network_changed(&self) {}
}

/// Runtime info used to build `DeckInfo`.
#[derive(Debug, Clone, Default)]
pub struct ServerRuntimeInfo {
    /// The listener is accepting connections.
    pub listening: bool,
    /// The port actually bound (resolves `ServerConfig::port == 0`).
    pub port: u16,
    /// Current LAN IPv4 addresses, best first.
    pub addresses: Vec<String>,
    /// Windows reports a connected LAN network as Public, so its firewall blocks the phone.
    /// `None` when unknown (always on other OSes).
    pub public_network: Option<bool>,
    /// Certificate fingerprint (lowercase hex SHA-256 of the DER).
    pub cert_sha256: String,
    /// The mDNS service is registered.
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
    shared: Arc<Shared>,
    handle: axum_server::Handle<SocketAddr>,
    serve_task: Mutex<Option<JoinHandle<()>>>,
    network_task: JoinHandle<()>,
    mdns: Mutex<Option<MdnsAdvertiser>>,
    mdns_advertising: AtomicBool,
    listening: Arc<AtomicBool>,
    /// Serializes [`DeckServer::shutdown`]; `true` once it completed.
    shutdown: tokio::sync::Mutex<bool>,
}

impl std::fmt::Debug for DeckServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeckServer")
            .field("port", &self.inner.shared.port)
            .field("fingerprint", &self.inner.shared.fingerprint)
            .finish_non_exhaustive()
    }
}

impl DeckServer {
    /// Bind `0.0.0.0:<port>`, load/create the certificate, start mDNS. Must be called inside a tokio runtime.
    pub async fn start(config: ServerConfig, backend: Arc<dyn DeckBackend>) -> Result<Self, ServerError> {
        Self::start_with(config, backend, Timeouts::default()).await
    }

    /// [`DeckServer::start`] with custom protocol timers (tests use short ones).
    pub(crate) async fn start_with(
        config: ServerConfig,
        backend: Arc<dyn DeckBackend>,
        timeouts: Timeouts,
    ) -> Result<Self, ServerError> {
        let data_dir = config.data_dir.clone();
        let identity = tokio::task::spawn_blocking(move || identity::load_or_create(&data_dir))
            .await
            .map_err(|e| ServerError::Cert(format!("certificate task failed: {e}")))??;
        let tls = identity::tls_config(&identity)?;

        let listener = bind(config.port)?;
        let port = listener.local_addr()?.port();
        let server = axum_server::from_tcp_rustls(listener, axum_server::tls_rustls::RustlsConfig::from_config(tls))?;
        let network = tokio::task::spawn_blocking(NetworkInfo::probe).await.unwrap_or_default();

        let shared = Arc::new(Shared {
            status: StatusReporter::spawn(backend.clone()),
            config,
            backend,
            registry: Registry::default(),
            pairing: Mutex::new(Pairing::default()),
            timeouts,
            port,
            fingerprint: identity.fingerprint,
            network: RwLock::new(network),
        });
        let network_task = tokio::spawn(watch_network(Arc::downgrade(&shared), timeouts.network_poll, NetworkInfo::probe));

        let handle = axum_server::Handle::new();
        let listening = Arc::new(AtomicBool::new(true));
        let serve_task = {
            let app = routes::router(shared.clone());
            let server = server
                .handle(handle.clone())
                // Drop TCP/TLS connections that never send a request.
                .first_request_timeout(Duration::from_secs(10));
            let listening = listening.clone();
            tokio::spawn(async move {
                if let Err(e) = server.serve(app.into_make_service()).await {
                    tracing::error!(error = %e, "deck server stopped");
                }
                listening.store(false, Ordering::Release);
            })
        };
        tracing::info!(port, fingerprint = %shared.fingerprint, "deck server listening");

        let mdns = if shared.config.advertise_mdns { start_mdns(&shared).await } else { None };
        Ok(Self {
            inner: Arc::new(Inner {
                mdns_advertising: AtomicBool::new(mdns.is_some()),
                mdns: Mutex::new(mdns),
                shared,
                handle,
                serve_task: Mutex::new(Some(serve_task)),
                network_task,
                listening,
                shutdown: tokio::sync::Mutex::new(false),
            }),
        })
    }

    /// The configuration the server was started with (`port` as requested; see
    /// [`DeckServer::runtime_info`] for the bound port).
    pub fn config(&self) -> &ServerConfig {
        &self.inner.shared.config
    }

    /// Send to every authenticated connection.
    pub fn broadcast(&self, msg: &ServerMsg) {
        self.inner.shared.registry.broadcast(&protocol::encode(msg));
    }

    /// Send to every authenticated connection of `device_id`.
    pub fn send_to(&self, device_id: &str, msg: &ServerMsg) {
        self.inner.shared.registry.send_to(device_id, &protocol::encode(msg));
    }

    /// Open a pairing window (replaces any previous code).
    pub fn begin_pairing(&self, ttl: Duration) -> PairingInfo {
        let shared = &self.inner.shared;
        let code = pairing::generate_code();
        let ttl = shared.pairing.lock().open(code.clone(), ttl, std::time::Instant::now());
        let ttl_ms = i64::try_from(ttl.as_millis()).unwrap_or(i64::MAX);
        tracing::info!(ttl_s = ttl.as_secs(), "deck pairing window opened");
        pairing::pairing_info(PairingDetails {
            code,
            expires_at: now_ms().saturating_add(ttl_ms),
            hosts: shared.network.read().addresses.clone(),
            port: shared.port,
            cert_sha256: &shared.fingerprint,
            server_id: &shared.config.server_id,
            server_name: &shared.config.server_name,
        })
    }

    /// Re-read the host's network now instead of waiting for the next poll (e.g. right before a
    /// pairing window opens, so its QR code carries the current LAN addresses). Tells the backend
    /// when the value changed, like the poll does.
    pub async fn refresh_network(&self) {
        let Ok(info) = tokio::task::spawn_blocking(NetworkInfo::probe).await else { return };
        let shared = &self.inner.shared;
        if shared.set_network(info) {
            tracing::info!(network = ?*shared.network.read(), "deck host network changed");
            let backend = shared.backend.clone();
            let _ = tokio::task::spawn_blocking(move || backend.network_changed()).await;
        }
    }

    /// Close the pairing window, if any.
    pub fn cancel_pairing(&self) {
        self.inner.shared.pairing.lock().cancel();
    }

    /// Whether a pairing code can currently be redeemed.
    pub fn is_pairing(&self) -> bool {
        self.inner.shared.pairing.lock().is_open(std::time::Instant::now())
    }

    /// Close a device's connections (`revoked = true` sends `revoked` then closes with 4403, and
    /// refuses the device from then on, including a `hello` already being checked).
    pub fn disconnect_device(&self, device_id: &str, revoked: bool) {
        let registry = &self.inner.shared.registry;
        let closed = if revoked {
            registry.revoke(
                device_id,
                &[protocol::encode(&ServerMsg::Revoked)],
                close_code::REVOKED,
                "revoked",
            )
        } else {
            registry.close_device(device_id, &[], CLOSE_NORMAL, "disconnected")
        };
        tracing::info!(device = device_id, revoked, connections = closed, "deck device disconnected by the app");
    }

    /// Current listener, address, certificate and connection details. The network values are at
    /// most one poll interval (5 s) old.
    pub fn runtime_info(&self) -> ServerRuntimeInfo {
        let shared = &self.inner.shared;
        let network = shared.network.read().clone();
        ServerRuntimeInfo {
            listening: self.inner.listening.load(Ordering::Acquire),
            port: shared.port,
            addresses: network.addresses,
            public_network: network.public_network,
            cert_sha256: shared.fingerprint.clone(),
            mdns_advertising: self.inner.mdns_advertising.load(Ordering::Acquire),
            connected: shared.registry.connected_devices(),
        }
    }

    /// Close all connections with 1001, stop mDNS and the listener.
    pub async fn shutdown(&self) {
        let mut done = self.inner.shutdown.lock().await;
        if *done {
            return;
        }
        let shared = &self.inner.shared;
        let grace = shared.timeouts.shutdown_grace;
        tracing::info!("deck server shutting down");

        shared.registry.stop(close_code::GOING_AWAY);
        shared.pairing.lock().cancel();
        self.inner.network_task.abort();
        let mdns = self.inner.mdns.lock().take();
        if let Some(mdns) = mdns {
            mdns.stop();
        }
        self.inner.mdns_advertising.store(false, Ordering::Release);

        // Stop accepting; plain HTTP requests in flight get a short grace period.
        self.inner.handle.graceful_shutdown(Some(grace / 2));
        let serve_task = self.inner.serve_task.lock().take();
        if let Some(mut task) = serve_task
            && tokio::time::timeout(grace, &mut task).await.is_err()
        {
            self.inner.handle.shutdown();
            task.abort();
        }
        self.inner.listening.store(false, Ordering::Release);

        // WebSocket sessions are not tracked by the HTTP server; wait for their close handshakes.
        if !shared.registry.wait_empty(grace).await {
            tracing::warn!(remaining = shared.registry.len(), "deck connections still closing after shutdown");
        }
        *done = true;
    }
}

/// Bind the listening socket on all IPv4 interfaces.
fn bind(port: u16) -> Result<std::net::TcpListener, ServerError> {
    std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, port)).map_err(|e| match e.kind() {
        std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied => ServerError::PortInUse(port),
        _ => ServerError::Io(e),
    })
}

/// Read the network with `probe` (on the blocking pool) every `every` until the server is gone,
/// and tell the backend when it changed.
async fn watch_network<P>(shared: Weak<Shared>, every: Duration, probe: P)
where
    P: Fn() -> NetworkInfo + Clone + Send + 'static,
{
    // The first value was read at start.
    let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        let Ok(info) = tokio::task::spawn_blocking(probe.clone()).await else { continue };
        let Some(shared) = shared.upgrade() else { return };
        if shared.set_network(info) {
            tracing::info!(network = ?*shared.network.read(), "deck host network changed");
            let backend = shared.backend.clone();
            drop(shared);
            let _ = tokio::task::spawn_blocking(move || backend.network_changed()).await;
        }
    }
}

/// Register the mDNS service; failures are logged and leave the server running without it.
async fn start_mdns(shared: &Shared) -> Option<MdnsAdvertiser> {
    let ad = Advertisement {
        server_name: shared.config.server_name.clone(),
        server_id: shared.config.server_id.clone(),
        port: shared.port,
        fingerprint: shared.fingerprint.clone(),
    };
    match tokio::task::spawn_blocking(move || MdnsAdvertiser::start(&ad)).await {
        Ok(Ok(advertiser)) => Some(advertiser),
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "mDNS advertising unavailable");
            None
        }
        Err(e) => {
            tracing::warn!(error = %e, "mDNS advertising task failed");
            None
        }
    }
}

/// SHA-256 (lowercase hex) of a DER certificate — the value the phone pins.
pub fn cert_fingerprint(der: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(der))
}
