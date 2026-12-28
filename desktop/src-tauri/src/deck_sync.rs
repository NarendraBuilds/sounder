//! Pure projections between the app state and the deck protocol: `DeckState`, preset lists,
//! library deltas and the `DeckInfo` shown in the UI.

use std::collections::{BTreeSet, HashMap};

use sounder_model::deck::{DeckClip, DeckPage, DeckPreset, DeckState, ServerMsg};
use sounder_model::{ClipId, DeckInfo, DeviceId, PairedDevice, Preset, Profile, Settings};
use sounder_server::ServerRuntimeInfo;

/// The live state shown on the deck's header.
pub fn deck_state(settings: &Settings, gate_open: bool, profile: Option<&Profile>) -> DeckState {
    DeckState {
        fx_enabled: settings.voice.fx_enabled,
        preset_id: settings.voice.active_preset_id.clone(),
        mic_muted: settings.audio.mic_muted,
        gate_open,
        soundboard_db: settings.audio.soundboard_volume_db,
        voice_db: settings.audio.voice_volume_db,
        monitor_db: settings.audio.monitor_volume_db,
        active_profile_id: profile.map(|p| p.id.clone()),
        active_profile_name: profile.map(|p| p.name.clone()),
    }
}

/// Presets as the deck lists them.
pub fn deck_presets(presets: &[Preset]) -> Vec<DeckPreset> {
    presets.iter().map(|p| DeckPreset { id: p.id.clone(), name: p.name.clone(), emoji: p.emoji.clone() }).collect()
}

/// Build a `libraryDelta` from a change notification.
///
/// `lookup` returns the deck projection of a clip under the current visibility (`None` when it
/// was deleted or is hidden, in which case it is sent as a delete). `pages` is the replacement
/// page list when pages changed.
pub fn build_delta(
    base_version: u64,
    version: u64,
    upserted: &[ClipId],
    deleted: &[ClipId],
    mut lookup: impl FnMut(&str) -> Option<DeckClip>,
    pages: Option<Vec<DeckPage>>,
) -> ServerMsg {
    let mut seen = BTreeSet::new();
    let mut upserts = Vec::new();
    let mut deletes: Vec<ClipId> = Vec::new();
    let deleted_set: BTreeSet<&str> = deleted.iter().map(String::as_str).collect();
    for id in upserted {
        if deleted_set.contains(id.as_str()) || !seen.insert(id.clone()) {
            continue;
        }
        match lookup(id) {
            Some(clip) => upserts.push(clip),
            None => deletes.push(id.clone()),
        }
    }
    for id in deleted {
        if seen.insert(id.clone()) {
            deletes.push(id.clone());
        }
    }
    ServerMsg::LibraryDelta { base_version, version, upserts, deletes, pages }
}

/// Connection info reported by the server's backend callbacks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeviceStatus {
    /// Currently connected.
    pub connected: bool,
    /// Last measured round trip.
    pub rtt_ms: Option<u32>,
}

/// Paired devices with live connection info merged in.
pub fn merge_devices(
    mut devices: Vec<PairedDevice>,
    runtime: Option<&ServerRuntimeInfo>,
    statuses: &HashMap<DeviceId, DeviceStatus>,
) -> Vec<PairedDevice> {
    for d in &mut devices {
        let live = runtime.and_then(|r| r.connected.iter().find(|(id, _)| *id == d.id));
        let status = statuses.get(&d.id).copied().unwrap_or_default();
        let running = runtime.is_some_and(|r| r.listening);
        d.connected = live.is_some() || (running && status.connected);
        d.rtt_ms = if d.connected { live.and_then(|(_, rtt)| *rtt).or(status.rtt_ms) } else { None };
    }
    devices
}

/// Inputs for [`deck_info`].
pub struct DeckInfoInput<'a> {
    /// Runtime info of the running server, if any.
    pub runtime: Option<&'a ServerRuntimeInfo>,
    /// Port from settings (used while stopped).
    pub port: u16,
    /// Persistent server id.
    pub server_id: &'a str,
    /// Display name.
    pub server_name: &'a str,
    /// Addresses to show while stopped.
    pub fallback_addresses: Vec<String>,
    /// Paired devices (with live info merged).
    pub devices: Vec<PairedDevice>,
    /// Last server error.
    pub last_error: Option<String>,
    /// Last known certificate fingerprint.
    pub cert_sha256: &'a str,
}

/// The deck section of `AppState`.
pub fn deck_info(input: DeckInfoInput<'_>) -> DeckInfo {
    match input.runtime {
        Some(rt) => DeckInfo {
            listening: rt.listening,
            port: if rt.port == 0 { input.port } else { rt.port },
            server_id: input.server_id.to_string(),
            server_name: input.server_name.to_string(),
            addresses: if rt.addresses.is_empty() { input.fallback_addresses } else { rt.addresses.clone() },
            public_network: rt.public_network == Some(true),
            cert_sha256: if rt.cert_sha256.is_empty() { input.cert_sha256.to_string() } else { rt.cert_sha256.clone() },
            paired_devices: input.devices,
            mdns_advertising: rt.mdns_advertising,
            last_error: input.last_error,
        },
        None => DeckInfo {
            listening: false,
            port: input.port,
            server_id: input.server_id.to_string(),
            server_name: input.server_name.to_string(),
            addresses: input.fallback_addresses,
            // Only checked while the server runs (it needs a COM call on Windows).
            public_network: false,
            cert_sha256: input.cert_sha256.to_string(),
            paired_devices: input.devices,
            mdns_advertising: false,
            last_error: input.last_error,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sounder_model::{ContentRating, PlaybackMode, builtin_profiles};
    use std::collections::BTreeMap;

    fn dclip(id: &str) -> DeckClip {
        DeckClip {
            id: id.into(),
            name: id.into(),
            emoji: String::new(),
            color: String::new(),
            duration_ms: 1000,
            is_favorite: false,
            favorite_order: None,
            playback_mode: PlaybackMode::PlayRestart,
            hotkey: None,
            content_rating: ContentRating::Clean,
            misleading: false,
            facets: BTreeMap::new(),
        }
    }

    fn device(id: &str) -> PairedDevice {
        PairedDevice {
            id: id.into(),
            name: "Pixel".into(),
            platform: "android 15".into(),
            paired_at: 1,
            last_seen_at: None,
            connected: false,
            rtt_ms: None,
        }
    }

    #[test]
    fn state_from_settings() {
        let mut s = Settings::default();
        s.voice.fx_enabled = true;
        s.audio.mic_muted = true;
        s.audio.soundboard_volume_db = -9.0;
        let profiles = builtin_profiles();
        let st = deck_state(&s, true, profiles.first());
        assert!(st.fx_enabled && st.mic_muted && st.gate_open);
        assert_eq!(st.soundboard_db, -9.0);
        assert_eq!(st.preset_id, s.voice.active_preset_id);
        assert_eq!(st.active_profile_id.as_deref(), Some("pr_default"));
        assert!(deck_state(&s, false, None).active_profile_name.is_none());
    }

    #[test]
    fn presets_projection() {
        let presets = sounder_dsp::presets::builtin_presets();
        let d = deck_presets(&presets);
        assert_eq!(d.len(), presets.len());
        assert_eq!(d[0].id, presets[0].id);
    }

    #[test]
    fn delta_turns_hidden_upserts_into_deletes_and_dedupes() {
        let up = vec!["c_1".to_string(), "c_2".into(), "c_1".into(), "c_3".into()];
        let del = vec!["c_3".to_string(), "c_4".into()];
        let msg = build_delta(4, 6, &up, &del, |id| (id != "c_2").then(|| dclip(id)), None);
        let ServerMsg::LibraryDelta { base_version, version, upserts, deletes, pages } = msg else {
            panic!("not a delta");
        };
        assert_eq!((base_version, version), (4, 6));
        assert_eq!(upserts.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["c_1"]);
        assert_eq!(deletes, vec!["c_2".to_string(), "c_3".into(), "c_4".into()]);
        assert!(pages.is_none());
    }

    #[test]
    fn delta_carries_pages() {
        let page = DeckPage {
            id: "favorites".into(),
            title: "Favorites".into(),
            emoji: String::new(),
            kind: sounder_model::deck::DeckPageKind::Favorites,
            clip_ids: vec![],
        };
        let msg = build_delta(1, 2, &[], &[], |_| None, Some(vec![page]));
        assert!(matches!(msg, ServerMsg::LibraryDelta { pages: Some(p), .. } if p.len() == 1));
    }

    #[test]
    fn devices_merge_live_status() {
        let rt = ServerRuntimeInfo {
            listening: true,
            port: 47820,
            connected: vec![("d_1".into(), Some(12))],
            ..Default::default()
        };
        let mut statuses = HashMap::new();
        statuses.insert("d_2".to_string(), DeviceStatus { connected: true, rtt_ms: Some(30) });
        statuses.insert("d_3".to_string(), DeviceStatus { connected: false, rtt_ms: Some(5) });
        let merged = merge_devices(vec![device("d_1"), device("d_2"), device("d_3")], Some(&rt), &statuses);
        assert!(merged[0].connected && merged[0].rtt_ms == Some(12));
        assert!(merged[1].connected && merged[1].rtt_ms == Some(30));
        assert!(!merged[2].connected && merged[2].rtt_ms.is_none());
        // Without a running server nothing is connected.
        let merged = merge_devices(vec![device("d_2")], None, &statuses);
        assert!(!merged[0].connected);
    }

    #[test]
    fn info_running_and_stopped() {
        let rt = ServerRuntimeInfo {
            listening: true,
            port: 50000,
            addresses: vec!["10.0.0.2".into()],
            public_network: Some(true),
            cert_sha256: "ab".into(),
            mdns_advertising: true,
            connected: vec![],
        };
        let i = deck_info(DeckInfoInput {
            runtime: Some(&rt),
            port: 47820,
            server_id: "srv_1",
            server_name: "PC",
            fallback_addresses: vec!["1.1.1.1".into()],
            devices: vec![],
            last_error: None,
            cert_sha256: "",
        });
        assert!(i.listening && i.mdns_advertising);
        assert_eq!(i.port, 50000);
        assert_eq!(i.addresses, vec!["10.0.0.2".to_string()]);
        assert_eq!(i.cert_sha256, "ab");
        assert!(i.public_network, "a Public network profile is shown");
        let unknown = ServerRuntimeInfo { public_network: None, ..rt.clone() };
        let i2 = deck_info(DeckInfoInput {
            runtime: Some(&unknown),
            port: 47820,
            server_id: "srv_1",
            server_name: "PC",
            fallback_addresses: vec![],
            devices: vec![],
            last_error: None,
            cert_sha256: "",
        });
        assert!(!i2.public_network, "unknown (not Windows) is not a warning");
        let i = deck_info(DeckInfoInput {
            runtime: None,
            port: 47820,
            server_id: "srv_1",
            server_name: "PC",
            fallback_addresses: vec!["1.1.1.1".into()],
            devices: vec![device("d_1")],
            last_error: Some("port 47820 unavailable".into()),
            cert_sha256: "cd",
        });
        assert!(!i.listening && !i.public_network);
        assert_eq!(i.port, 47820);
        assert_eq!(i.addresses, vec!["1.1.1.1".to_string()]);
        assert_eq!(i.paired_devices.len(), 1);
        assert_eq!(i.last_error.as_deref(), Some("port 47820 unavailable"));
    }
}
