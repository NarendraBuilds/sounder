//! Audio device, engine status and live-meter types shared by the engine, the desktop UI and the deck.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::ClipId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum DeviceDirection {
    Input,
    Output,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct AudioDeviceInfo {
    /// Device name as reported by the OS; also used as its stable id in settings.
    pub name: String,
    pub direction: DeviceDirection,
    pub is_default: bool,
    /// Looks like a virtual cable endpoint (VB-Audio CABLE, VoiceMeeter, BlackHole…).
    pub is_virtual: bool,
    pub channels: u16,
    pub default_sample_rate: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct AudioDevices {
    pub inputs: Vec<AudioDeviceInfo>,
    pub outputs: Vec<AudioDeviceInfo>,
    /// Output endpoint we would route the virtual mic to (e.g. "CABLE Input (VB-Audio Virtual Cable)").
    pub suggested_virtual_output: Option<String>,
    /// The capture endpoint games should select as their mic (e.g. "CABLE Output (VB-Audio Virtual Cable)").
    pub suggested_game_input: Option<String>,
    pub virtual_cable_installed: bool,
    /// Where to get a virtual cable driver if none is installed.
    pub virtual_cable_download_url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct EngineStatus {
    pub running: bool,
    pub input_device: Option<String>,
    pub virtual_output_device: Option<String>,
    pub monitor_device: Option<String>,
    pub input_ok: bool,
    pub virtual_output_ok: bool,
    pub monitor_ok: bool,
    /// Estimated added mic -> virtual mic latency (buffers + DSP lookahead), ms.
    pub estimated_latency_ms: f32,
    /// Latency added by the active voice chain alone, ms.
    pub chain_latency_ms: f32,
    /// Buffer under/overruns since start (crackles).
    pub xruns: u32,
    pub last_error: Option<String>,
}

/// Live levels, emitted ~20×/s.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct Meters {
    /// Raw mic RMS level, dBFS (-120 when silent).
    pub mic_rms_db: f32,
    pub mic_peak_db: f32,
    /// Virtual mic output peak, dBFS.
    pub output_peak_db: f32,
    /// Current limiter gain reduction, dB (>= 0).
    pub limiter_reduction_db: f32,
    /// Mic gate state after PTT/VAD.
    pub gate_open: bool,
    /// Number of clips currently sounding.
    pub active_clips: u32,
    /// DSP time / available time for the last blocks (0..1+). > 1 = overload.
    pub dsp_load: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum PlaybackState {
    Queued,
    Playing,
    Stopped,
}

/// Clip playback progress / state change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct PlaybackEvent {
    pub clip_id: ClipId,
    /// Engine voice id; several voices of the same clip can overlap.
    #[ts(type = "number")]
    pub voice_id: u64,
    pub state: PlaybackState,
    pub pos_ms: u32,
    pub dur_ms: u32,
}
