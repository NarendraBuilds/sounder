//! Shared data model for Sounder.
//!
//! Every type that crosses a process or crate boundary lives here:
//! * the desktop UI <-> Rust core IPC (Tauri commands/events) — TypeScript bindings are generated
//!   into `desktop/src/bindings/` with `cargo test -p sounder-model --features export-ts`;
//! * the deck WebSocket protocol spoken with the Android app ([`deck`]), documented in `docs/PROTOCOL.md`;
//! * the persisted library rows (the library crate maps these to SQLite).
//!
//! Conventions:
//! * JSON field names are camelCase; enum unit variants are camelCase strings.
//! * Timestamps are Unix epoch **milliseconds** (`i64`, exported to TS as `number`).
//! * Volumes/gains are in dB (`f32`), durations in ms.
//! * IDs are opaque strings with a type prefix (`c_` clip, `col_` collection, `p_` preset,
//!   `hk_` hotkey, `pr_` profile, `d_` paired device, `srv_` server instance).

pub mod app;
pub mod audio;
pub mod clip;
pub mod content;
pub mod deck;
pub mod hotkey;
pub mod preset;
pub mod profile;
pub mod query;
pub mod settings;
pub mod taxonomy;

pub use app::*;
pub use audio::*;
pub use clip::*;
pub use content::*;
pub use hotkey::*;
pub use preset::*;
pub use profile::*;
pub use query::*;
pub use settings::*;
pub use taxonomy::*;

/// Opaque identifiers (see crate docs for prefixes).
pub type ClipId = String;
pub type CollectionId = String;
pub type PresetId = String;
pub type HotkeyId = String;
pub type ProfileId = String;
pub type DeviceId = String;

/// Version of the deck WebSocket protocol implemented by this build.
pub const DECK_PROTOCOL_VERSION: u32 = 1;
/// Default TCP port of the deck server.
pub const DEFAULT_DECK_PORT: u16 = 47820;
/// mDNS / DNS-SD service type advertised by the deck server.
pub const MDNS_SERVICE_TYPE: &str = "_sounder._tcp.local.";
/// Internal sample rate of the audio engine and of decoded clip buffers.
pub const ENGINE_SAMPLE_RATE: u32 = 48_000;
/// Integrated loudness target for imported clips (EBU R128).
pub const DEFAULT_TARGET_LUFS: f32 = -16.0;
/// True-peak ceiling of the always-on output limiter.
pub const DEFAULT_LIMITER_CEILING_DB: f32 = -1.0;

#[cfg(test)]
mod tests;
