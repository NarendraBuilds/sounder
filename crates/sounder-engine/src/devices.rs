//! Device enumeration and virtual-cable detection.

use sounder_model::AudioDevices;

/// Substrings (case-insensitive) that identify virtual audio cable endpoints.
pub const VIRTUAL_DEVICE_HINTS: &[&str] =
    &["cable", "vb-audio", "voicemeeter", "blackhole", "virtual", "loopback", "soundflower"];

pub const VB_CABLE_URL: &str = "https://vb-audio.com/Cable/";

pub fn list_devices() -> AudioDevices {
    // STUB
    AudioDevices {
        inputs: Vec::new(),
        outputs: Vec::new(),
        suggested_virtual_output: None,
        suggested_game_input: None,
        virtual_cable_installed: false,
        virtual_cable_download_url: VB_CABLE_URL.into(),
    }
}
