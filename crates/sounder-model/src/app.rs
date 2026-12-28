//! Desktop-app level types used by the Tauri IPC layer.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{DeviceId, EngineStatus, ProfileId, Settings};

/// Snapshot returned by `get_app_state` (and re-sent on `app://state` events).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct AppState {
    pub version: String,
    /// `windows` | `macos` | `linux`
    pub platform: String,
    pub settings: Settings,
    pub engine: EngineStatus,
    pub active_profile_id: ProfileId,
    /// True when the active profile was auto-detected from the foreground app (vs. pinned).
    pub profile_auto: bool,
    pub deck: DeckInfo,
    #[ts(type = "number")]
    pub library_version: u64,
    pub data_dir: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct DeckInfo {
    pub listening: bool,
    pub port: u16,
    pub server_id: String,
    pub server_name: String,
    /// LAN IPv4 addresses the phone can reach.
    pub addresses: Vec<String>,
    /// Windows treats the PC's network as Public, so its firewall blocks the phone until the
    /// network is switched to Private. Always false where this can't be detected.
    pub public_network: bool,
    /// SHA-256 of the TLS certificate, lowercase hex.
    pub cert_sha256: String,
    pub paired_devices: Vec<PairedDevice>,
    pub mdns_advertising: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct PairedDevice {
    pub id: DeviceId,
    pub name: String,
    /// e.g. "android 14", "web"
    pub platform: String,
    #[ts(type = "number")]
    pub paired_at: i64,
    #[ts(type = "number | null")]
    pub last_seen_at: Option<i64>,
    pub connected: bool,
    /// Last measured round trip, ms.
    pub rtt_ms: Option<u32>,
}

/// Returned by `begin_pairing`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct PairingInfo {
    /// 8-character code (A–Z, 2–9, no ambiguous chars), also typed manually on the phone.
    pub code: String,
    pub uri: String,
    /// QR code of `uri` as an SVG document.
    pub qr_svg: String,
    #[ts(type = "number")]
    pub expires_at: i64,
    pub hosts: Vec<String>,
    pub port: u16,
    /// First 8 hex chars of the cert fingerprint, grouped for visual comparison during manual pairing.
    pub fingerprint_short: String,
}

/// Result of a play request from any trigger (UI, hotkey, deck).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "type")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum PlayOutcome {
    #[serde(rename_all = "camelCase")]
    Started {
        #[ts(type = "number")]
        voice_id: u64,
    },
    /// PlayStop/Loop mode: the press stopped the clip.
    Stopped,
    Queued,
    #[serde(rename_all = "camelCase")]
    RateLimited { retry_after_ms: u32 },
    /// Hidden by fair-play/visibility rules in the active profile.
    #[serde(rename_all = "camelCase")]
    Blocked { reason: String },
}

/// Payload of `app://error` and `app://toast` events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct Toast {
    pub level: ToastLevel,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum ToastLevel {
    Info,
    Success,
    Warning,
    Error,
}

/// A newer Sounder release, returned by `check_for_update`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct UpdateInfo {
    /// Version of the release (semver, no leading `v`).
    pub version: String,
    /// Version running now.
    pub current_version: String,
    /// Release notes (markdown), if the release has any.
    pub notes: Option<String>,
    /// Publish date (RFC 3339), if known.
    pub date: Option<String>,
}

/// Progress of `install_update`, emitted as `app://update`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct UpdateProgress {
    pub phase: UpdatePhase,
    /// Bytes downloaded so far.
    #[ts(type = "number")]
    pub downloaded: u64,
    /// Download size in bytes, when the server reports it.
    #[ts(type = "number | null")]
    pub total: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum UpdatePhase {
    /// Downloading the signed installer.
    Downloading,
    /// Verified and handed to the installer; Sounder closes and restarts.
    Installing,
}
