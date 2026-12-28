//! Global hotkeys and macros (PRD §6.5).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ClipId, CollectionId, HotkeyId, PresetId, ProfileId};

/// A trigger bound to a macro. `profile_id = None` means the binding is active in every profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct Hotkey {
    pub id: HotkeyId,
    pub name: String,
    pub enabled: bool,
    pub profile_id: Option<ProfileId>,
    pub trigger: Trigger,
    /// Steps run in order. A single `playClip` step is the common case.
    pub steps: Vec<MacroStep>,
}

/// Accelerator strings use the Tauri global-shortcut syntax, e.g. `"CommandOrControl+Alt+1"`,
/// `"Shift+F13"`, `"Numpad1"`, `"F13"`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "type")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum Trigger {
    /// Fires on press; the release is forwarded so hold-to-play clips stop on release.
    #[serde(rename_all = "camelCase")]
    Shortcut { accelerator: String },
    /// Fires when pressed twice within `window_ms`.
    #[serde(rename_all = "camelCase")]
    DoubleTap { accelerator: String, window_ms: u32 },
    /// Leader key, then `key` within `timeout_ms` (one leader gives many bindings).
    #[serde(rename_all = "camelCase")]
    Chord { leader: String, key: String, timeout_ms: u32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "type")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum MacroStep {
    #[serde(rename_all = "camelCase")]
    PlayClip { clip_id: ClipId },
    #[serde(rename_all = "camelCase")]
    StopClip { clip_id: ClipId },
    #[serde(rename_all = "camelCase")]
    PlayRandom { collection_id: CollectionId },
    StopAll,
    #[serde(rename_all = "camelCase")]
    SetPreset { preset_id: PresetId },
    ToggleFx,
    #[serde(rename_all = "camelCase")]
    SetFx { enabled: bool },
    ToggleMicMute,
    #[serde(rename_all = "camelCase")]
    SetSoundboardVolume { db: f32 },
    #[serde(rename_all = "camelCase")]
    AdjustSoundboardVolume { delta_db: f32 },
    #[serde(rename_all = "camelCase")]
    Wait { ms: u32 },
    /// Tell connected decks to switch page.
    #[serde(rename_all = "camelCase")]
    SwitchDeckPage { page_id: String },
}

/// A hotkey conflict found by `check_hotkey_conflicts` (PRD FR-5.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct HotkeyConflict {
    pub kind: ConflictKind,
    /// Human-readable description, e.g. "Bound to 'Ability 1' in VALORANT by default".
    pub message: String,
    /// Other Sounder hotkey that uses the same accelerator, if any.
    pub hotkey_id: Option<HotkeyId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum ConflictKind {
    /// Another Sounder hotkey (same profile or global).
    Sounder,
    /// Default game bind for the profile's game.
    GameBind,
    /// OS / common app shortcut (Alt+Tab, Win+…, Ctrl+Alt+Del, Discord overlay…).
    System,
    /// Single printable key without modifiers: it will also type into the game/chat.
    BareKey,
    /// The OS refused to register it (already taken by another app).
    Unavailable,
}
