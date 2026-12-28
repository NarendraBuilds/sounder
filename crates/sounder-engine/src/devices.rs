//! Device enumeration and virtual-cable detection.
//!
//! The pure helpers ([`is_virtual_name`], [`suggest_virtual_output`], [`suggest_game_input`],
//! [`build_devices`]) work on plain device lists and are unit-tested; [`list_devices`] feeds
//! them from the system's default audio host (WASAPI on Windows).

use cpal::traits::{DeviceTrait, HostTrait};
use sounder_model::{AudioDeviceInfo, AudioDevices, DeviceDirection};

/// Substrings (case-insensitive) that identify virtual audio cable endpoints.
pub const VIRTUAL_DEVICE_HINTS: &[&str] =
    &["cable", "vb-audio", "voicemeeter", "blackhole", "virtual", "loopback", "soundflower"];

/// Where to get VB-Audio Virtual Cable when no virtual cable is installed.
pub const VB_CABLE_URL: &str = "https://vb-audio.com/Cable/";

/// Lowest [`virtual_output_score`] that counts as a known virtual-cable family.
const KNOWN_FAMILY_SCORE: u32 = 60;

/// Does this device name look like a virtual cable endpoint?
pub fn is_virtual_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    VIRTUAL_DEVICE_HINTS.iter().any(|h| lower.contains(h))
}

/// How well a playback endpoint fits as the virtual mic (0 = not a known virtual cable).
///
/// VB-Audio CABLE "Input" (100) > CABLE-A/B… Input (90) > VoiceMeeter Input (80) > VoiceMeeter
/// Aux/VAIO3 Input (75) > BlackHole (70) > "Virtual Audio Cable" lines (60).
pub fn virtual_output_score(name: &str) -> u32 {
    let n = name.to_ascii_lowercase();
    let vb = n.contains("vb-audio");
    if vb && (n.starts_with("cable input") || n.starts_with("cable in ")) {
        100
    } else if vb && n.starts_with("cable-") && n.contains("input") {
        90
    } else if n.contains("voicemeeter") && n.contains("input") {
        if n.contains("aux") || n.contains("vaio3") { 75 } else { 80 }
    } else if n.contains("blackhole") {
        70
    } else if n.contains("virtual audio cable") {
        60
    } else if vb && n.contains("cable") {
        65
    } else {
        0
    }
}

/// Best playback endpoint to use as the virtual mic, if a known virtual cable is present.
pub fn suggest_virtual_output(outputs: &[AudioDeviceInfo]) -> Option<String> {
    best_virtual_output(outputs.iter().map(|d| d.name.as_str())).map(str::to_owned)
}

/// [`suggest_virtual_output`] over plain names.
pub fn best_virtual_output<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    names
        .into_iter()
        .map(|n| (virtual_output_score(n), n))
        .filter(|(score, _)| *score >= KNOWN_FAMILY_SCORE)
        .max_by_key(|(score, n)| (*score, std::cmp::Reverse(n.len())))
        .map(|(_, n)| n)
}

/// The capture endpoint games should pick as their microphone for `virtual_output`
/// ("CABLE Input (…)" → "CABLE Output (…)", BlackHole → itself).
pub fn suggest_game_input(inputs: &[AudioDeviceInfo], virtual_output: &str) -> Option<String> {
    let find = |wanted: &str| inputs.iter().find(|d| d.name.eq_ignore_ascii_case(wanted)).map(|d| d.name.clone());
    let lower = virtual_output.to_ascii_lowercase();
    for (from, to) in [("input", "output"), (" in ", " out ")] {
        if let Some(i) = lower.find(from) {
            let swapped = format!("{}{}{}", &lower[..i], to, &lower[i + from.len()..]);
            if let Some(name) = find(&swapped) {
                return Some(name);
            }
        }
    }
    if let Some(name) = find(virtual_output) {
        return Some(name);
    }
    let family = paren_part(&lower)?;
    inputs
        .iter()
        .find(|d| {
            let n = d.name.to_ascii_lowercase();
            paren_part(&n) == Some(family) && n.contains("output")
        })
        .map(|d| d.name.clone())
}

/// Text inside the last `( … )` of a device name ("CABLE Input (VB-Audio Virtual Cable)" →
/// "VB-Audio Virtual Cable").
fn paren_part(name: &str) -> Option<&str> {
    let open = name.rfind('(')?;
    let close = open + name[open..].find(')')?;
    let inner = name[open + 1..close].trim();
    (!inner.is_empty()).then_some(inner)
}

/// Assemble [`AudioDevices`] (suggestions included) from enumerated lists.
pub fn build_devices(inputs: Vec<AudioDeviceInfo>, outputs: Vec<AudioDeviceInfo>) -> AudioDevices {
    let suggested_virtual_output = suggest_virtual_output(&outputs);
    let suggested_game_input = suggested_virtual_output.as_deref().and_then(|v| suggest_game_input(&inputs, v));
    let virtual_cable_installed = suggested_virtual_output.is_some();
    AudioDevices {
        inputs,
        outputs,
        suggested_virtual_output,
        suggested_game_input,
        virtual_cable_installed,
        virtual_cable_download_url: VB_CABLE_URL.into(),
    }
}

/// Enumerate the system's input and output devices and detect virtual cables.
pub fn list_devices() -> AudioDevices {
    let host = cpal::default_host();
    let default_in = host.default_input_device().and_then(|d| device_name(&d));
    let default_out = host.default_output_device().and_then(|d| device_name(&d));
    let inputs = match host.input_devices() {
        Ok(it) => collect_infos(it, DeviceDirection::Input, default_in.as_deref()),
        Err(e) => {
            tracing::warn!(error = %e, "cannot enumerate input devices");
            Vec::new()
        }
    };
    let outputs = match host.output_devices() {
        Ok(it) => collect_infos(it, DeviceDirection::Output, default_out.as_deref()),
        Err(e) => {
            tracing::warn!(error = %e, "cannot enumerate output devices");
            Vec::new()
        }
    };
    build_devices(inputs, outputs)
}

fn collect_infos(devices: impl Iterator<Item = cpal::Device>, direction: DeviceDirection, default: Option<&str>) -> Vec<AudioDeviceInfo> {
    let mut out: Vec<AudioDeviceInfo> = Vec::new();
    for d in devices {
        let Some(name) = device_name(&d) else { continue };
        if out.iter().any(|o| o.name == name) {
            continue;
        }
        let config = match direction {
            DeviceDirection::Input => d.default_input_config(),
            DeviceDirection::Output => d.default_output_config(),
        };
        let (channels, default_sample_rate) = config.map(|c| (c.channels(), c.sample_rate())).unwrap_or((0, 0));
        out.push(AudioDeviceInfo {
            is_default: default == Some(name.as_str()),
            is_virtual: is_virtual_name(&name),
            name,
            direction,
            channels,
            default_sample_rate,
        });
    }
    out
}

/// The user-facing name of a device (also its id in settings).
pub(crate) fn device_name(device: &cpal::Device) -> Option<String> {
    device.description().ok().map(|d| d.name().to_owned())
}

/// Device names currently present, for hot-plug detection and device selection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DeviceSnapshot {
    /// Capture endpoint names.
    pub(crate) inputs: Vec<String>,
    /// Playback endpoint names.
    pub(crate) outputs: Vec<String>,
    /// Default capture endpoint.
    pub(crate) default_input: Option<String>,
    /// Default playback endpoint.
    pub(crate) default_output: Option<String>,
}

impl DeviceSnapshot {
    /// Read the current device names from `host` (cheap: no format queries).
    pub(crate) fn take(host: &cpal::Host) -> Self {
        Self {
            inputs: host.input_devices().map(|it| unique_names(it)).unwrap_or_default(),
            outputs: host.output_devices().map(|it| unique_names(it)).unwrap_or_default(),
            default_input: host.default_input_device().and_then(|d| device_name(&d)),
            default_output: host.default_output_device().and_then(|d| device_name(&d)),
        }
    }
}

fn unique_names(devices: impl Iterator<Item = cpal::Device>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for d in devices {
        if let Some(n) = device_name(&d)
            && !names.contains(&n)
        {
            names.push(n);
        }
    }
    names
}

/// Find a device by exact name (input or output side).
pub(crate) fn find_device(host: &cpal::Host, input: bool, name: &str) -> Option<cpal::Device> {
    let found = if input {
        host.input_devices().ok().and_then(|mut it| it.find(|d| device_name(d).as_deref() == Some(name)))
    } else {
        host.output_devices().ok().and_then(|mut it| it.find(|d| device_name(d).as_deref() == Some(name)))
    };
    found.or_else(|| {
        let default = if input { host.default_input_device() } else { host.default_output_device() };
        default.filter(|d| device_name(d).as_deref() == Some(name))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(name: &str, direction: DeviceDirection) -> AudioDeviceInfo {
        AudioDeviceInfo {
            name: name.into(),
            direction,
            is_default: false,
            is_virtual: is_virtual_name(name),
            channels: 2,
            default_sample_rate: 48_000,
        }
    }

    fn outs(names: &[&str]) -> Vec<AudioDeviceInfo> {
        names.iter().map(|n| dev(n, DeviceDirection::Output)).collect()
    }

    fn ins(names: &[&str]) -> Vec<AudioDeviceInfo> {
        names.iter().map(|n| dev(n, DeviceDirection::Input)).collect()
    }

    #[test]
    fn detects_virtual_names() {
        assert!(is_virtual_name("CABLE Input (VB-Audio Virtual Cable)"));
        assert!(is_virtual_name("BlackHole 2ch"));
        assert!(is_virtual_name("VoiceMeeter Input (VB-Audio VoiceMeeter VAIO)"));
        assert!(!is_virtual_name("Speakers (Realtek(R) Audio)"));
        assert!(!is_virtual_name("Microphone (HD Pro Webcam C920)"));
    }

    #[test]
    fn suggests_vb_cable_input_over_other_families() {
        let o = outs(&[
            "Speakers (Realtek(R) Audio)",
            "VoiceMeeter Input (VB-Audio VoiceMeeter VAIO)",
            "CABLE-A Input (VB-Audio Cable A)",
            "CABLE Input (VB-Audio Virtual Cable)",
        ]);
        assert_eq!(suggest_virtual_output(&o).as_deref(), Some("CABLE Input (VB-Audio Virtual Cable)"));
        let o = outs(&["Speakers (Realtek(R) Audio)", "VoiceMeeter Aux Input (VB-Audio VoiceMeeter AUX VAIO)", "VoiceMeeter Input (VB-Audio VoiceMeeter VAIO)"]);
        assert_eq!(suggest_virtual_output(&o).as_deref(), Some("VoiceMeeter Input (VB-Audio VoiceMeeter VAIO)"));
        assert_eq!(suggest_virtual_output(&outs(&["BlackHole 2ch", "MacBook Pro Speakers"])).as_deref(), Some("BlackHole 2ch"));
    }

    #[test]
    fn no_suggestion_without_a_known_cable() {
        let o = outs(&["Speakers (Realtek(R) Audio)", "Stereo Loopback Thing"]);
        assert_eq!(suggest_virtual_output(&o), None);
        let d = build_devices(ins(&["Microphone (USB)"]), o);
        assert!(!d.virtual_cable_installed);
        assert_eq!(d.suggested_game_input, None);
        assert_eq!(d.virtual_cable_download_url, VB_CABLE_URL);
    }

    #[test]
    fn game_input_is_the_matching_capture_side() {
        let i = ins(&["Microphone (USB)", "CABLE Output (VB-Audio Virtual Cable)", "VoiceMeeter Output (VB-Audio VoiceMeeter VAIO)"]);
        assert_eq!(
            suggest_game_input(&i, "CABLE Input (VB-Audio Virtual Cable)").as_deref(),
            Some("CABLE Output (VB-Audio Virtual Cable)")
        );
        assert_eq!(
            suggest_game_input(&i, "VoiceMeeter Input (VB-Audio VoiceMeeter VAIO)").as_deref(),
            Some("VoiceMeeter Output (VB-Audio VoiceMeeter VAIO)")
        );
        assert_eq!(suggest_game_input(&ins(&["BlackHole 2ch"]), "BlackHole 2ch").as_deref(), Some("BlackHole 2ch"));
        let i = ins(&["CABLE Out 16 Ch (VB-Audio Virtual Cable)"]);
        assert_eq!(
            suggest_game_input(&i, "CABLE In 16 Ch (VB-Audio Virtual Cable)").as_deref(),
            Some("CABLE Out 16 Ch (VB-Audio Virtual Cable)")
        );
        let i = ins(&["Line 1 Output (Virtual Audio Cable)"]);
        assert_eq!(suggest_game_input(&i, "Line 1 (Virtual Audio Cable)").as_deref(), Some("Line 1 Output (Virtual Audio Cable)"));
        assert_eq!(suggest_game_input(&ins(&["Microphone (USB)"]), "CABLE Input (VB-Audio Virtual Cable)"), None);
    }

    #[test]
    fn build_devices_fills_suggestions() {
        let d = build_devices(
            ins(&["Microphone (USB)", "CABLE Output (VB-Audio Virtual Cable)"]),
            outs(&["Speakers", "CABLE Input (VB-Audio Virtual Cable)"]),
        );
        assert!(d.virtual_cable_installed);
        assert_eq!(d.suggested_virtual_output.as_deref(), Some("CABLE Input (VB-Audio Virtual Cable)"));
        assert_eq!(d.suggested_game_input.as_deref(), Some("CABLE Output (VB-Audio Virtual Cable)"));
    }

    #[test]
    fn paren_part_extracts_family() {
        assert_eq!(paren_part("cable input (vb-audio virtual cable)"), Some("vb-audio virtual cable"));
        assert_eq!(paren_part("speakers"), None);
        assert_eq!(paren_part("broken ( "), None);
    }

    #[test]
    #[ignore = "needs audio hardware"]
    fn lists_system_devices() {
        let d = list_devices();
        assert!(!d.inputs.is_empty() || !d.outputs.is_empty());
        assert!(d.outputs.iter().all(|o| o.direction == DeviceDirection::Output));
    }
}
