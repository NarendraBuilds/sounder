//! Pure device selection: settings + the devices present → which endpoints to open.

use sounder_model::AudioSettings;

use crate::devices::{DeviceSnapshot, best_virtual_output, is_virtual_name};
use crate::io::Role;

/// Endpoints to open, plus human-readable notes about fallbacks taken.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Selection {
    /// Microphone.
    pub(crate) input: Option<String>,
    /// Virtual-cable playback endpoint (the virtual mic).
    pub(crate) virtual_out: Option<String>,
    /// Headphones.
    pub(crate) monitor: Option<String>,
    /// Fallbacks taken (shown in `EngineStatus::last_error`).
    pub(crate) notes: Vec<String>,
}

impl Selection {
    /// The device that clocks the engine and what it plays: the virtual mic, else the monitor
    /// (monitor-only mode).
    pub(crate) fn master(&self) -> Option<(&str, Role)> {
        match (&self.virtual_out, &self.monitor) {
            (Some(v), _) => Some((v.as_str(), Role::Virtual)),
            (None, Some(m)) => Some((m.as_str(), Role::Monitor)),
            (None, None) => None,
        }
    }

    /// The monitor device when it runs as its own stream (i.e. the virtual mic is the master).
    pub(crate) fn separate_monitor(&self) -> Option<&str> {
        self.virtual_out.as_ref().and(self.monitor.as_deref())
    }
}

/// Decide which devices to open.
///
/// * A configured device that is missing falls back to the default (virtual output: to the
///   auto-detected cable), with a note.
/// * The default input is skipped when it is a virtual cable (it would loop our own output back).
/// * No virtual cable → monitor-only mode, with a note.
/// * The monitor never plays into the virtual output.
pub(crate) fn select_devices(settings: &AudioSettings, snap: &DeviceSnapshot) -> Selection {
    let mut notes = Vec::new();
    let input = pick_input(settings.input_device.as_deref(), snap, &mut notes);
    let virtual_out = pick_virtual(settings.virtual_output_device.as_deref(), snap, &mut notes);
    let monitor = pick_monitor(settings.monitor_device.as_deref(), snap, virtual_out.as_deref(), &mut notes);
    Selection { input, virtual_out, monitor, notes }
}

fn has(list: &[String], name: &str) -> bool {
    list.iter().any(|n| n == name)
}

fn pick_input(wanted: Option<&str>, snap: &DeviceSnapshot, notes: &mut Vec<String>) -> Option<String> {
    if let Some(name) = wanted {
        if has(&snap.inputs, name) {
            return Some(name.to_owned());
        }
        notes.push(format!("microphone \"{name}\" not found, using the default input"));
    }
    let default = snap.default_input.as_deref().filter(|d| !is_virtual_name(d));
    let pick = default.map(str::to_owned).or_else(|| snap.inputs.iter().find(|n| !is_virtual_name(n)).cloned());
    if pick.is_none() {
        notes.push("no microphone found".to_owned());
    }
    pick
}

fn pick_virtual(wanted: Option<&str>, snap: &DeviceSnapshot, notes: &mut Vec<String>) -> Option<String> {
    if let Some(name) = wanted {
        if has(&snap.outputs, name) {
            return Some(name.to_owned());
        }
        notes.push(format!("virtual output \"{name}\" not found"));
    }
    let pick = best_virtual_output(snap.outputs.iter().map(String::as_str)).map(str::to_owned);
    if pick.is_none() {
        notes.push("no virtual cable found: running monitor-only (install VB-Audio Virtual Cable)".to_owned());
    }
    pick
}

fn pick_monitor(wanted: Option<&str>, snap: &DeviceSnapshot, virtual_out: Option<&str>, notes: &mut Vec<String>) -> Option<String> {
    let not_virtual_out = |n: &str| Some(n) != virtual_out;
    if let Some(name) = wanted {
        if !not_virtual_out(name) {
            notes.push("the monitor device is the virtual output, using the default output instead".to_owned());
        } else if has(&snap.outputs, name) {
            return Some(name.to_owned());
        } else {
            notes.push(format!("monitor \"{name}\" not found, using the default output"));
        }
    }
    let default = snap.default_output.as_deref().filter(|d| not_virtual_out(d));
    let pick = default
        .map(str::to_owned)
        .or_else(|| snap.outputs.iter().find(|n| not_virtual_out(n) && !is_virtual_name(n)).cloned());
    if pick.is_none() {
        notes.push("no monitor device found".to_owned());
    }
    pick
}

#[cfg(test)]
mod tests {
    use super::*;

    const CABLE_IN: &str = "CABLE Input (VB-Audio Virtual Cable)";
    const CABLE_OUT: &str = "CABLE Output (VB-Audio Virtual Cable)";
    const MIC: &str = "Microphone (USB Audio)";
    const SPEAKERS: &str = "Speakers (Realtek(R) Audio)";
    const HEADSET: &str = "Headset (Arctis 7)";

    fn snap(inputs: &[&str], outputs: &[&str], din: Option<&str>, dout: Option<&str>) -> DeviceSnapshot {
        DeviceSnapshot {
            inputs: inputs.iter().map(|s| s.to_string()).collect(),
            outputs: outputs.iter().map(|s| s.to_string()).collect(),
            default_input: din.map(str::to_owned),
            default_output: dout.map(str::to_owned),
        }
    }

    fn typical() -> DeviceSnapshot {
        snap(&[MIC, CABLE_OUT], &[SPEAKERS, HEADSET, CABLE_IN], Some(MIC), Some(SPEAKERS))
    }

    #[test]
    fn defaults_and_auto_detected_cable() {
        let s = select_devices(&AudioSettings::default(), &typical());
        assert_eq!(s.input.as_deref(), Some(MIC));
        assert_eq!(s.virtual_out.as_deref(), Some(CABLE_IN));
        assert_eq!(s.monitor.as_deref(), Some(SPEAKERS));
        assert!(s.notes.is_empty(), "{:?}", s.notes);
        assert_eq!(s.master(), Some((CABLE_IN, Role::Virtual)));
        assert_eq!(s.separate_monitor(), Some(SPEAKERS));
    }

    #[test]
    fn configured_devices_are_used() {
        let settings = AudioSettings { monitor_device: Some(HEADSET.into()), ..AudioSettings::default() };
        assert_eq!(select_devices(&settings, &typical()).monitor.as_deref(), Some(HEADSET));
    }

    #[test]
    fn missing_devices_fall_back_with_notes() {
        let settings = AudioSettings {
            input_device: Some("Old Mic".into()),
            virtual_output_device: Some("Gone Cable".into()),
            monitor_device: Some("Old Headset".into()),
            ..AudioSettings::default()
        };
        let s = select_devices(&settings, &typical());
        assert_eq!(s.input.as_deref(), Some(MIC));
        assert_eq!(s.virtual_out.as_deref(), Some(CABLE_IN), "auto-detected cable");
        assert_eq!(s.monitor.as_deref(), Some(SPEAKERS));
        assert_eq!(s.notes.len(), 3, "{:?}", s.notes);
    }

    #[test]
    fn no_cable_means_monitor_only() {
        let s = select_devices(&AudioSettings::default(), &snap(&[MIC], &[SPEAKERS], Some(MIC), Some(SPEAKERS)));
        assert_eq!(s.virtual_out, None);
        assert_eq!(s.master(), Some((SPEAKERS, Role::Monitor)));
        assert_eq!(s.separate_monitor(), None);
        assert!(s.notes.iter().any(|n| n.contains("monitor-only")));
    }

    #[test]
    fn virtual_default_input_is_skipped() {
        let s = select_devices(&AudioSettings::default(), &snap(&[CABLE_OUT, MIC], &[CABLE_IN], Some(CABLE_OUT), None));
        assert_eq!(s.input.as_deref(), Some(MIC));
        let s = select_devices(&AudioSettings::default(), &snap(&[CABLE_OUT], &[CABLE_IN], Some(CABLE_OUT), None));
        assert_eq!(s.input, None);
        assert!(s.notes.iter().any(|n| n.contains("no microphone")));
        // Explicitly configured virtual inputs are honoured.
        let settings = AudioSettings { input_device: Some(CABLE_OUT.into()), ..AudioSettings::default() };
        assert_eq!(select_devices(&settings, &snap(&[CABLE_OUT], &[], None, None)).input.as_deref(), Some(CABLE_OUT));
    }

    #[test]
    fn monitor_never_plays_into_the_virtual_output() {
        let s = select_devices(&AudioSettings::default(), &snap(&[MIC], &[CABLE_IN, HEADSET], Some(MIC), Some(CABLE_IN)));
        assert_eq!(s.virtual_out.as_deref(), Some(CABLE_IN));
        assert_eq!(s.monitor.as_deref(), Some(HEADSET));
        let settings = AudioSettings { monitor_device: Some(CABLE_IN.into()), ..AudioSettings::default() };
        let s = select_devices(&settings, &snap(&[MIC], &[CABLE_IN], Some(MIC), Some(CABLE_IN)));
        assert_eq!(s.monitor, None);
        assert_eq!(s.master(), Some((CABLE_IN, Role::Virtual)));
    }

    #[test]
    fn nothing_present() {
        let s = select_devices(&AudioSettings::default(), &DeviceSnapshot::default());
        assert_eq!((s.input.clone(), s.virtual_out.clone(), s.monitor.clone()), (None, None, None));
        assert_eq!(s.master(), None);
        assert_eq!(s.notes.len(), 3);
    }
}
