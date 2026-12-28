//! Deck protocol: JSON text frames over a TLS WebSocket (`wss://<host>:<port>/ws`).
//! The authoritative prose spec is `docs/PROTOCOL.md`; keep the two in sync.
//!
//! * Client → server messages are tagged by `"op"`, server → client by `"ev"`.
//! * The first client message on a connection must be [`ClientMsg::Hello`] or [`ClientMsg::Pair`]
//!   (within 5 s), otherwise the server closes with code 4401.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ClipId, ClipQuery, ContentRating, DeviceId, Facet, FacetDef, PlaybackMode, PlaybackState, PresetId};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "op", rename_all = "camelCase")]
#[ts(rename = "DeckClientMsg")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum ClientMsg {
    /// Authenticate a previously paired device.
    #[serde(rename_all = "camelCase")]
    Hello { device_id: DeviceId, token: String, proto: u32, app_version: String },
    /// Pair a new device using the one-time code from the desktop QR / pairing screen.
    #[serde(rename_all = "camelCase")]
    Pair { pairing_code: String, device_name: String, platform: String, proto: u32, app_version: String },
    /// Latency probe; answered with [`ServerMsg::Pong`].
    #[serde(rename_all = "camelCase")]
    Ping {
        #[ts(type = "number")]
        ts: i64,
    },
    /// Tile pressed. For hold-to-play clips the client must send [`ClientMsg::Release`] on finger up.
    #[serde(rename_all = "camelCase")]
    Play { clip_id: ClipId },
    #[serde(rename_all = "camelCase")]
    Release { clip_id: ClipId },
    #[serde(rename_all = "camelCase")]
    Stop { clip_id: ClipId },
    StopAll,
    Panic,
    #[serde(rename_all = "camelCase")]
    SetPreset { preset_id: PresetId },
    #[serde(rename_all = "camelCase")]
    SetFx { enabled: bool },
    #[serde(rename_all = "camelCase")]
    SetMicMuted { muted: bool },
    #[serde(rename_all = "camelCase")]
    SetVolume { target: VolumeTarget, db: f32 },
    #[serde(rename_all = "camelCase")]
    ToggleFavorite { clip_id: ClipId },
    #[serde(rename_all = "camelCase")]
    ReorderFavorites { clip_ids: Vec<ClipId> },
    /// Server-side filter/search; answered with [`ServerMsg::QueryResult`].
    #[serde(rename_all = "camelCase")]
    Query { request_id: String, query: ClipQuery },
    /// Ask for a short preview of the clip to play on the phone; answered with [`ServerMsg::PreviewData`].
    #[serde(rename_all = "camelCase")]
    Preview { request_id: String, clip_id: ClipId },
    /// Ask for a fresh [`ServerMsg::LibrarySnapshot`].
    RequestSnapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum VolumeTarget {
    Soundboard,
    Voice,
    Monitor,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "ev", rename_all = "camelCase")]
#[ts(rename = "DeckServerMsg")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum ServerMsg {
    /// Sent after a successful `hello`. Followed immediately by `librarySnapshot` and `state`.
    #[serde(rename_all = "camelCase")]
    Welcome { server_id: String, server_name: String, proto: u32, app_version: String, device_id: DeviceId },
    /// Sent after a successful `pair`. The client must persist `device_id` + `token` and use `hello` next time.
    /// The server then continues as if `hello` succeeded (sends `welcome`, snapshot, state).
    #[serde(rename_all = "camelCase")]
    Paired { device_id: DeviceId, token: String, server_id: String, server_name: String },
    #[serde(rename_all = "camelCase")]
    Error { code: ErrorCode, message: String, request_id: Option<String> },
    #[serde(rename_all = "camelCase")]
    Pong {
        #[ts(type = "number")]
        ts: i64,
        #[ts(type = "number")]
        server_ts: i64,
    },
    #[serde(rename_all = "camelCase")]
    LibrarySnapshot {
        #[ts(type = "number")]
        version: u64,
        clips: Vec<DeckClip>,
        pages: Vec<DeckPage>,
        presets: Vec<DeckPreset>,
        taxonomy: Vec<FacetDef>,
    },
    /// Incremental change. Apply only if `base_version` equals the client's version, else `requestSnapshot`.
    #[serde(rename_all = "camelCase")]
    LibraryDelta {
        #[ts(type = "number")]
        base_version: u64,
        #[ts(type = "number")]
        version: u64,
        upserts: Vec<DeckClip>,
        deletes: Vec<ClipId>,
        /// Full replacement page list when pages changed.
        pages: Option<Vec<DeckPage>>,
    },
    #[serde(rename_all = "camelCase")]
    Playback { clip_id: ClipId, state: PlaybackState, pos_ms: u32, dur_ms: u32 },
    State(DeckState),
    #[serde(rename_all = "camelCase")]
    QueryResult { request_id: String, clip_ids: Vec<ClipId>, total: u32 },
    /// `data_b64` is a mono 16-bit PCM WAV (24 kHz), at most ~8 s.
    #[serde(rename_all = "camelCase")]
    PreviewData { request_id: String, clip_id: ClipId, mime: String, data_b64: String },
    /// A play request was refused by the spam guard.
    #[serde(rename_all = "camelCase")]
    RateLimited { clip_id: ClipId, retry_after_ms: u32 },
    /// Desktop macro asked decks to show a page.
    #[serde(rename_all = "camelCase")]
    ShowPage { page_id: String },
    /// The desktop revoked this device; the client should forget its credentials.
    Revoked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct DeckState {
    pub fx_enabled: bool,
    pub preset_id: PresetId,
    pub mic_muted: bool,
    pub gate_open: bool,
    pub soundboard_db: f32,
    pub voice_db: f32,
    pub monitor_db: f32,
    pub active_profile_id: Option<String>,
    pub active_profile_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum ErrorCode {
    Unauthorized,
    InvalidPairingCode,
    PairingExpired,
    ProtocolMismatch,
    UnknownClip,
    BadRequest,
    RateLimited,
    Internal,
}

/// Clip as seen by the deck (no file paths, no provenance).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct DeckClip {
    pub id: ClipId,
    pub name: String,
    pub emoji: String,
    pub color: String,
    pub duration_ms: u32,
    pub is_favorite: bool,
    pub favorite_order: Option<i32>,
    pub playback_mode: PlaybackMode,
    /// Display label of the first hotkey bound to this clip, e.g. "Ctrl+Alt+1".
    pub hotkey: Option<String>,
    pub content_rating: ContentRating,
    pub misleading: bool,
    /// Stored + derived facet values (so the phone can filter offline).
    pub facets: BTreeMap<Facet, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct DeckPage {
    pub id: String,
    pub title: String,
    pub emoji: String,
    pub kind: DeckPageKind,
    pub clip_ids: Vec<ClipId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum DeckPageKind {
    Favorites,
    Collection,
    Agent,
    Recent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct DeckPreset {
    pub id: PresetId,
    pub name: String,
    pub emoji: String,
}

/// Contents of the pairing QR code / deep link:
/// `sounder://pair?v=1&h=<ip>[,<ip>…]&p=<port>&c=<code>&fp=<sha256-hex>&id=<server-id>&n=<urlencoded name>`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct PairingPayload {
    pub version: u32,
    pub hosts: Vec<String>,
    pub port: u16,
    pub code: String,
    /// SHA-256 of the server's DER certificate, lowercase hex, no separators. The client pins it.
    pub cert_sha256: String,
    pub server_id: String,
    pub server_name: String,
}

impl PairingPayload {
    pub fn to_uri(&self) -> String {
        fn enc(s: &str) -> String {
            let mut out = String::new();
            for b in s.bytes() {
                match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
                    _ => out.push_str(&format!("%{b:02X}")),
                }
            }
            out
        }
        format!(
            "sounder://pair?v={}&h={}&p={}&c={}&fp={}&id={}&n={}",
            self.version,
            self.hosts.iter().map(|h| enc(h)).collect::<Vec<_>>().join(","),
            self.port,
            enc(&self.code),
            self.cert_sha256,
            enc(&self.server_id),
            enc(&self.server_name)
        )
    }
}

/// WebSocket close codes used by the server.
pub mod close_code {
    /// Not authenticated in time / bad token.
    pub const UNAUTHORIZED: u16 = 4401;
    /// Device was revoked.
    pub const REVOKED: u16 = 4403;
    /// Incompatible protocol version.
    pub const PROTOCOL_MISMATCH: u16 = 4426;
    /// Server shutting down.
    pub const GOING_AWAY: u16 = 1001;
}
