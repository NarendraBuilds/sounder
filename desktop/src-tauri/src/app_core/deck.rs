//! Deck server lifecycle (runs only while enabled and a device is paired or pairing is open),
//! pairing, and the [`DeckBackend`] bridge the server calls into.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use base64::Engine as _;
use parking_lot::{Mutex, RwLock};
use sounder_model::deck::{ClientMsg, DeckState, ErrorCode, ServerMsg};
use sounder_model::{DeckInfo, DeviceId, PairingInfo, PlayOutcome, Settings, ToastLevel};
use sounder_server::{DeckBackend, DeckServer, PressedClip, ServerConfig};

use super::{AppCore, CoreError, CoreResult, now_ms};
use crate::deck_sync::{DeckInfoInput, DeviceStatus, deck_info, deck_presets, deck_state, merge_devices};
use crate::playback::{Origin, blocked_reason};

/// Lifetime of a pairing window (PRD: 5 minutes).
pub const PAIRING_TTL: Duration = Duration::from_secs(300);
/// Sample rate / length of deck preview audio.
const PREVIEW_RATE: u32 = 24_000;
const PREVIEW_MAX_MS: u32 = 8_000;
const SERVER_ID_FILE: &str = "deck-server-id";

/// Deck server state owned by the core.
pub(super) struct DeckRuntime {
    pub(super) server: RwLock<Option<DeckServer>>,
    lifecycle: tokio::sync::Mutex<()>,
    server_id: String,
    /// (port, server name) the running server was started with.
    running: Mutex<Option<(u16, String)>>,
    statuses: Mutex<HashMap<DeviceId, DeviceStatus>>,
    last_error: Mutex<Option<String>>,
    cert_sha256: Mutex<String>,
    pairing_until: Mutex<Option<Instant>>,
    pairing_gen: AtomicU64,
    /// Library version the decks last received (base of the next delta).
    pub(super) sent_version: AtomicU64,
}

impl DeckRuntime {
    pub(super) fn new(data_dir: &Path, library_version: u64) -> Self {
        Self {
            server: RwLock::new(None),
            lifecycle: tokio::sync::Mutex::new(()),
            server_id: load_server_id(data_dir),
            running: Mutex::new(None),
            statuses: Mutex::new(HashMap::new()),
            last_error: Mutex::new(None),
            cert_sha256: Mutex::new(String::new()),
            pairing_until: Mutex::new(None),
            pairing_gen: AtomicU64::new(0),
            sent_version: AtomicU64::new(library_version),
        }
    }

    fn pairing_open(&self) -> bool {
        self.pairing_until.lock().is_some_and(|until| until > Instant::now())
    }
}

/// Valid persisted server id (`srv_` + 32 hex chars).
fn valid_server_id(id: &str) -> bool {
    id.strip_prefix("srv_").is_some_and(|rest| rest.len() == 32 && rest.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Load the persistent server id, creating it on first use.
fn load_server_id(data_dir: &Path) -> String {
    let path = data_dir.join(SERVER_ID_FILE);
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let existing = existing.trim();
        if valid_server_id(existing) {
            return existing.to_string();
        }
    }
    let id = format!("srv_{}", uuid::Uuid::new_v4().simple());
    if let Err(e) = std::fs::create_dir_all(data_dir).and_then(|_| std::fs::write(&path, &id)) {
        tracing::warn!("could not persist the deck server id: {e}");
    }
    id
}

fn deck_error(code: ErrorCode, message: impl Into<String>, request_id: Option<String>) -> ServerMsg {
    ServerMsg::Error { code, message: message.into(), request_id }
}

fn deck_error_for(e: &CoreError, request_id: Option<String>, not_found: ErrorCode) -> ServerMsg {
    let code = match e {
        CoreError::NotFound(_) => not_found,
        CoreError::Invalid(_) => ErrorCode::BadRequest,
        CoreError::Failed(_) => ErrorCode::Internal,
    };
    deck_error(code, e.to_string(), request_id)
}

impl AppCore {
    /// Whether the deck server is running.
    pub fn deck_running(&self) -> bool {
        self.deck.server.read().is_some()
    }

    /// Persistent server id.
    pub fn deck_server_id(&self) -> &str {
        &self.deck.server_id
    }

    fn deck_server_name(&self, settings: &Settings) -> String {
        settings
            .deck
            .server_name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.platform.computer_name())
    }

    /// Send a message to every connected deck (no-op while stopped).
    pub fn deck_broadcast(&self, msg: &ServerMsg) {
        let server = self.deck.server.read().clone();
        if let Some(server) = server {
            server.broadcast(msg);
        }
    }

    /// Schedule a deck `state` broadcast (coalesced).
    pub fn push_deck_state(&self) {
        self.signals.deck_state.notify_one();
    }

    /// The deck header state.
    pub fn deck_state(&self) -> DeckState {
        let settings = self.settings.read().clone();
        deck_state(&settings, self.gate_open(), self.active_profile().as_ref())
    }

    /// A full library snapshot under the current visibility.
    pub fn deck_snapshot(&self) -> ServerMsg {
        let vis = self.visibility();
        let deck_settings = self.settings.read().deck.clone();
        let version = self.library.version();
        let clips = self.library.deck_clips(&vis).unwrap_or_else(|e| {
            tracing::warn!("deck clips: {e}");
            Vec::new()
        });
        let pages = self.library.deck_pages(&vis, &deck_settings).unwrap_or_else(|e| {
            tracing::warn!("deck pages: {e}");
            Vec::new()
        });
        let presets = deck_presets(&self.library.presets().unwrap_or_default());
        ServerMsg::LibrarySnapshot { version, clips, pages, presets, taxonomy: self.taxonomy() }
    }

    /// Send a fresh snapshot to every deck.
    pub fn broadcast_snapshot(&self) {
        if !self.deck_running() {
            return;
        }
        let msg = self.deck_snapshot();
        if let ServerMsg::LibrarySnapshot { version, .. } = &msg {
            self.deck.sent_version.store(*version, Ordering::SeqCst);
        }
        self.deck_broadcast(&msg);
    }

    /// The deck section of the app state.
    pub fn deck_info(&self) -> DeckInfo {
        let settings = self.settings.read().clone();
        let devices = self.library.paired_devices().unwrap_or_else(|e| {
            tracing::warn!("paired devices: {e}");
            Vec::new()
        });
        let runtime = self.deck.server.read().as_ref().map(DeckServer::runtime_info);
        let statuses = self.deck.statuses.lock().clone();
        let devices = merge_devices(devices, runtime.as_ref(), &statuses);
        let name = self.deck_server_name(&settings);
        let cert = self.deck.cert_sha256.lock().clone();
        let fallback_addresses = if runtime.as_ref().is_some_and(|r| !r.addresses.is_empty()) {
            Vec::new()
        } else {
            self.platform.lan_addresses()
        };
        deck_info(DeckInfoInput {
            runtime: runtime.as_ref(),
            port: settings.deck.port,
            server_id: &self.deck.server_id,
            server_name: &name,
            fallback_addresses,
            devices,
            last_error: self.deck.last_error.lock().clone(),
            cert_sha256: &cert,
        })
    }

    /// Start, restart or stop the server to match settings, paired devices and the pairing window.
    pub async fn deck_reconcile(&self) {
        let _guard = self.deck.lifecycle.lock().await;
        let settings = self.settings();
        let library = self.library.clone();
        let has_devices = tokio::task::spawn_blocking(move || library.paired_devices().is_ok_and(|d| !d.is_empty()))
            .await
            .unwrap_or(false);
        let want = !self.is_shutting_down() && settings.deck.enabled && (has_devices || self.deck.pairing_open());
        let desired = (settings.deck.port, self.deck_server_name(&settings));
        let current = self.deck.server.read().clone();
        if let Some(server) = current {
            if want && self.deck.running.lock().as_ref() == Some(&desired) {
                return;
            }
            *self.deck.server.write() = None;
            *self.deck.running.lock() = None;
            server.shutdown().await;
            self.deck.statuses.lock().clear();
            tracing::info!("deck server stopped");
        }
        if want {
            let config = ServerConfig {
                port: desired.0,
                data_dir: self.data_dir.clone(),
                server_id: self.deck.server_id.clone(),
                server_name: desired.1.clone(),
                app_version: self.app_version.clone(),
                advertise_mdns: true,
            };
            let bridge: Arc<dyn DeckBackend> = Arc::new(DeckBridge { core: self.me.clone() });
            match DeckServer::start(config, bridge).await {
                Ok(server) => {
                    let info = server.runtime_info();
                    if !info.cert_sha256.is_empty() {
                        *self.deck.cert_sha256.lock() = info.cert_sha256;
                    }
                    *self.deck.server.write() = Some(server);
                    *self.deck.running.lock() = Some(desired);
                    *self.deck.last_error.lock() = None;
                    self.deck.sent_version.store(self.library.version(), Ordering::SeqCst);
                    tracing::info!("deck server started on port {}", settings.deck.port);
                }
                Err(e) => {
                    let message = e.to_string();
                    *self.deck.last_error.lock() = Some(message.clone());
                    self.toast(ToastLevel::Warning, format!("The deck server could not start: {message}"));
                }
            }
        }
        self.emit_state();
    }

    /// Open a pairing window (enables the deck and starts the server when needed).
    pub async fn begin_pairing(&self) -> CoreResult<PairingInfo> {
        if !self.settings.read().deck.enabled {
            self.mutate_settings(|s| s.deck.enabled = true);
        }
        let generation = self.deck.pairing_gen.fetch_add(1, Ordering::SeqCst) + 1;
        *self.deck.pairing_until.lock() = Some(Instant::now() + PAIRING_TTL);
        self.deck_reconcile().await;
        let server = self.deck.server.read().clone();
        let Some(server) = server else {
            *self.deck.pairing_until.lock() = None;
            let message = self.deck.last_error.lock().clone().unwrap_or_else(|| "The deck server is not running.".into());
            return Err(CoreError::Failed(message));
        };
        // The server polls the network every few seconds; a lease that just arrived (resume from
        // sleep) must still make it into the QR code.
        server.refresh_network().await;
        let info = server.begin_pairing(PAIRING_TTL);
        if let Some(me) = self.arc() {
            self.rt.spawn(async move {
                tokio::time::sleep(PAIRING_TTL + Duration::from_secs(1)).await;
                if me.deck.pairing_gen.load(Ordering::SeqCst) == generation {
                    *me.deck.pairing_until.lock() = None;
                    me.deck_reconcile().await;
                }
            });
        }
        self.emit_state();
        Ok(info)
    }

    /// Close the pairing window (stops the server when nothing is paired).
    pub async fn cancel_pairing(&self) {
        let server = self.deck.server.read().clone();
        if let Some(server) = server {
            server.cancel_pairing();
        }
        self.deck.pairing_gen.fetch_add(1, Ordering::SeqCst);
        *self.deck.pairing_until.lock() = None;
        self.deck_reconcile().await;
    }

    /// Whether a pairing window is open.
    pub fn pairing_open(&self) -> bool {
        self.deck.pairing_open()
    }

    /// Revoke a paired device: disconnect it and forget its token. The server refuses the device
    /// from the moment it is told, so a `hello` whose token was checked just before the token is
    /// deleted still can't open a session.
    pub async fn revoke_device(&self, device_id: &str) -> CoreResult<()> {
        let server = self.deck.server.read().clone();
        if let Some(server) = server {
            server.disconnect_device(device_id, true);
        }
        let id = device_id.to_string();
        // Idempotent: revoking a device that is already gone (double click, two windows) is not an error.
        match self.run_blocking(move |core| core.library.remove_paired_device(&id)).await? {
            Ok(()) | Err(sounder_library::LibraryError::NotFound(_)) => {}
            Err(e) => return Err(e.into()),
        }
        self.deck.statuses.lock().remove(device_id);
        self.deck_reconcile().await;
        Ok(())
    }

    /// Handle an authenticated deck command; returns the direct reply, if any.
    pub fn handle_deck_msg(&self, device_id: &str, msg: ClientMsg) -> Option<ServerMsg> {
        match msg {
            ClientMsg::Play { clip_id } => match self.play(&clip_id, Origin::Deck) {
                Ok(PlayOutcome::RateLimited { retry_after_ms }) => Some(ServerMsg::RateLimited { clip_id, retry_after_ms }),
                Ok(PlayOutcome::Blocked { reason }) => Some(deck_error(ErrorCode::UnknownClip, reason, None)),
                Ok(_) => None,
                Err(e) => Some(deck_error_for(&e, None, ErrorCode::UnknownClip)),
            },
            ClientMsg::Release { clip_id } => {
                self.release_clip(&clip_id);
                None
            }
            ClientMsg::Stop { clip_id } => {
                self.stop_clip(&clip_id);
                None
            }
            ClientMsg::StopAll => {
                self.stop_all();
                None
            }
            ClientMsg::Panic => {
                self.panic();
                None
            }
            ClientMsg::SetPreset { preset_id } => {
                self.set_active_preset(&preset_id).err().map(|e| deck_error(ErrorCode::BadRequest, e.to_string(), None))
            }
            ClientMsg::SetFx { enabled } => {
                self.set_fx_enabled(enabled);
                None
            }
            ClientMsg::SetMicMuted { muted } => {
                self.set_mic_muted(muted);
                None
            }
            ClientMsg::SetVolume { target, db } => {
                self.set_volume(target, db);
                None
            }
            ClientMsg::ToggleFavorite { clip_id } => self
                .library
                .toggle_favorite(&clip_id)
                .err()
                .map(|e| deck_error_for(&e.into(), None, ErrorCode::UnknownClip)),
            ClientMsg::ReorderFavorites { clip_ids } => self
                .library
                .reorder_favorites(&clip_ids)
                .err()
                .map(|e| deck_error_for(&e.into(), None, ErrorCode::UnknownClip)),
            ClientMsg::Query { request_id, mut query } => {
                query.visibility = None;
                match self.query_clips(query) {
                    Ok(page) => Some(ServerMsg::QueryResult {
                        request_id,
                        clip_ids: page.clips.into_iter().map(|c| c.id).collect(),
                        total: page.total,
                    }),
                    Err(e) => Some(deck_error_for(&e, Some(request_id), ErrorCode::BadRequest)),
                }
            }
            ClientMsg::Preview { request_id, clip_id } => match self.deck_preview(&clip_id) {
                Ok(data_b64) => Some(ServerMsg::PreviewData { request_id, clip_id, mime: "audio/wav".into(), data_b64 }),
                Err(e) => Some(deck_error_for(&e, Some(request_id), ErrorCode::UnknownClip)),
            },
            ClientMsg::Ping { ts } => Some(ServerMsg::Pong { ts, server_ts: now_ms() }),
            ClientMsg::RequestSnapshot => Some(self.deck_snapshot()),
            ClientMsg::Hello { .. } | ClientMsg::Pair { .. } => {
                tracing::debug!("deck {device_id}: unexpected handshake message");
                Some(deck_error(ErrorCode::BadRequest, "Already authenticated", None))
            }
        }
    }

    /// Base64 WAV preview of a visible clip for the phone.
    fn deck_preview(&self, clip_id: &str) -> CoreResult<String> {
        let clip = self.library.get_clip(clip_id)?.ok_or_else(|| CoreError::NotFound("Clip not found".into()))?;
        if let Some(reason) = blocked_reason(&clip, &self.visibility()) {
            return Err(CoreError::NotFound(reason));
        }
        let wav = self.library.render_wav(clip_id, PREVIEW_RATE, Some(PREVIEW_MAX_MS))?;
        Ok(base64::engine::general_purpose::STANDARD.encode(wav))
    }

    fn deck_device_status(&self, device_id: &str, connected: bool, rtt_ms: Option<u32>) {
        let changed = {
            let mut statuses = self.deck.statuses.lock();
            let entry = statuses.entry(device_id.to_string()).or_default();
            let changed = entry.connected != connected;
            *entry = DeviceStatus { connected, rtt_ms };
            changed
        };
        if changed {
            if connected && let Err(e) = self.library.touch_device(&device_id.to_string()) {
                tracing::debug!("touch device {device_id}: {e}");
            }
            self.emit_state();
        }
    }

    fn deck_register_device(&self, name: &str, platform: &str) -> Result<(DeviceId, String), String> {
        let (device, token) = self.library.add_paired_device(name, platform).map_err(|e| e.to_string())?;
        self.toast(ToastLevel::Success, format!("Paired with {}", device.name));
        self.emit_state();
        Ok((device.id, token))
    }
}

/// The [`DeckBackend`] handed to the server. Holds the core weakly (no reference cycle).
pub struct DeckBridge {
    core: Weak<AppCore>,
}

impl DeckBridge {
    /// Bridge for `core`.
    pub fn new(core: &Arc<AppCore>) -> Self {
        Self { core: Arc::downgrade(core) }
    }

    fn core(&self) -> Option<Arc<AppCore>> {
        self.core.upgrade()
    }
}

impl DeckBackend for DeckBridge {
    fn verify_device(&self, device_id: &str, token: &str) -> bool {
        let Some(core) = self.core() else { return false };
        core.library.verify_device_token(&device_id.to_string(), token).unwrap_or_else(|e| {
            tracing::warn!("verify device {device_id}: {e}");
            false
        })
    }

    fn register_device(&self, name: &str, platform: &str) -> Result<(DeviceId, String), String> {
        match self.core() {
            Some(core) => core.deck_register_device(name, platform),
            None => Err("Sounder is shutting down".into()),
        }
    }

    fn device_status(&self, device_id: &str, connected: bool, rtt_ms: Option<u32>) {
        if let Some(core) = self.core() {
            core.deck_device_status(device_id, connected, rtt_ms);
        }
    }

    fn snapshot(&self) -> ServerMsg {
        match self.core() {
            Some(core) => core.deck_snapshot(),
            None => ServerMsg::LibrarySnapshot {
                version: 0,
                clips: Vec::new(),
                pages: Vec::new(),
                presets: Vec::new(),
                taxonomy: sounder_model::taxonomy(),
            },
        }
    }

    fn state(&self) -> DeckState {
        match self.core() {
            Some(core) => core.deck_state(),
            None => deck_state(&Settings::default(), false, None),
        }
    }

    fn handle(&self, device_id: &str, msg: ClientMsg) -> Option<ServerMsg> {
        match self.core() {
            Some(core) => core.handle_deck_msg(device_id, msg),
            None => Some(deck_error(ErrorCode::Internal, "Sounder is shutting down", None)),
        }
    }

    fn release_pressed(&self, device_id: &str, pressed: Vec<PressedClip>) {
        if let Some(core) = self.core() {
            tracing::debug!(device = device_id, clips = pressed.len(), "deck dropped; releasing held clips");
            core.release_held_clips(&pressed);
        }
    }

    fn network_changed(&self) {
        // The deck section of the app state shows the addresses and the network profile.
        if let Some(core) = self.core() {
            core.emit_state();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_id_is_created_once_and_reused() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let a = load_server_id(dir.path());
        assert!(valid_server_id(&a), "{a}");
        assert_eq!(load_server_id(dir.path()), a);
        std::fs::write(dir.path().join(SERVER_ID_FILE), "garbage").unwrap_or_else(|e| panic!("{e}"));
        let b = load_server_id(dir.path());
        assert!(valid_server_id(&b) && b != a);
    }

    #[test]
    fn error_codes_follow_the_error_kind() {
        let m = deck_error_for(&CoreError::NotFound("x".into()), Some("r1".into()), ErrorCode::UnknownClip);
        assert!(matches!(m, ServerMsg::Error { code: ErrorCode::UnknownClip, request_id: Some(_), .. }));
        let m = deck_error_for(&CoreError::Invalid("x".into()), None, ErrorCode::UnknownClip);
        assert!(matches!(m, ServerMsg::Error { code: ErrorCode::BadRequest, .. }));
        let m = deck_error_for(&CoreError::Failed("x".into()), None, ErrorCode::UnknownClip);
        assert!(matches!(m, ServerMsg::Error { code: ErrorCode::Internal, .. }));
    }
}
