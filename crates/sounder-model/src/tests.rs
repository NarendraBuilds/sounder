use std::collections::BTreeMap;

use crate::deck::{ClientMsg, ServerMsg};
use crate::*;

#[test]
fn facet_keys_round_trip() {
    for f in Facet::ALL {
        assert_eq!(Facet::from_key(f.key()), Some(f));
        let json = serde_json::to_string(&f).unwrap();
        assert_eq!(json, format!("\"{}\"", f.key()));
    }
}

#[test]
fn taxonomy_covers_every_facet() {
    let tax = taxonomy();
    for f in Facet::ALL {
        assert!(tax.iter().any(|d| d.facet == f), "missing facet def {f:?}");
    }
    let agents = tax.iter().find(|d| d.facet == Facet::Agent).unwrap();
    assert!(agents.values.iter().any(|v| v.id == "kay-o"));
    assert!(agents.values.iter().any(|v| v.id == "announcer"));
}

#[test]
fn agent_ids() {
    assert_eq!(agent_id_from_name("KAY/O"), "kay-o");
    assert_eq!(agent_id_from_name("Jett"), "jett");
    assert_eq!(agent_id_from_name("  Brim stone "), "brim-stone");
}

#[test]
fn length_buckets() {
    assert_eq!(length_bucket(400), "micro");
    assert_eq!(length_bucket(1500), "short");
    assert_eq!(length_bucket(5000), "medium");
    assert_eq!(length_bucket(9000), "long");
}

#[test]
fn client_msg_wire_format() {
    let m = ClientMsg::Play { clip_id: "c_1".into() };
    assert_eq!(serde_json::to_string(&m).unwrap(), r#"{"op":"play","clipId":"c_1"}"#);
    let parsed: ClientMsg = serde_json::from_str(r#"{"op":"stopAll"}"#).unwrap();
    assert_eq!(parsed, ClientMsg::StopAll);
    let hello: ClientMsg =
        serde_json::from_str(r#"{"op":"hello","deviceId":"d_1","token":"t","proto":1,"appVersion":"0.1.0"}"#).unwrap();
    assert!(matches!(hello, ClientMsg::Hello { .. }));
}

#[test]
fn server_msg_wire_format() {
    let s = ServerMsg::State(deck::DeckState {
        fx_enabled: true,
        preset_id: "p_female_natural".into(),
        mic_muted: false,
        gate_open: false,
        soundboard_db: -3.0,
        voice_db: 0.0,
        monitor_db: -6.0,
        active_profile_id: None,
        active_profile_name: None,
    });
    let json = serde_json::to_value(&s).unwrap();
    assert_eq!(json["ev"], "state");
    assert_eq!(json["fxEnabled"], true);

    let p = ServerMsg::Playback { clip_id: "c_1".into(), state: PlaybackState::Playing, pos_ms: 0, dur_ms: 1800 };
    assert_eq!(
        serde_json::to_string(&p).unwrap(),
        r#"{"ev":"playback","clipId":"c_1","state":"playing","posMs":0,"durMs":1800}"#
    );
}

#[test]
fn effect_spec_wire_format() {
    let e = EffectSpec::PitchShift { semitones: 5.0, formant_percent: Some(15.0) };
    assert_eq!(serde_json::to_string(&e).unwrap(), r#"{"type":"pitchShift","semitones":5.0,"formantPercent":15.0}"#);
}

#[test]
fn settings_tolerate_missing_fields() {
    let s: Settings = serde_json::from_str(r#"{"audio":{"micGainDb":3.0}}"#).unwrap();
    assert_eq!(s.audio.mic_gain_db, 3.0);
    assert_eq!(s.audio.limiter_ceiling_db, DEFAULT_LIMITER_CEILING_DB);
    assert_eq!(s.playback.max_polyphony, 8);
}

#[test]
fn settings_from_before_updates_check_for_updates() {
    // A v0.1.0 settings file has no `checkForUpdates`: update checks default to on.
    let s: Settings = serde_json::from_str(r#"{"ui":{"onboardingComplete":true,"closeToTray":false}}"#).unwrap();
    assert!(s.ui.onboarding_complete);
    assert!(!s.ui.close_to_tray);
    assert!(s.ui.check_for_updates);
    // ... and no `valorantLinesNoticeAccepted`: the personal-use notice has not been seen yet.
    assert!(!s.ui.valorant_lines_notice_accepted);
}

#[test]
fn voice_line_wire_format() {
    let line = VoiceLine {
        id: "Line.mp3".into(),
        name: "Hello".into(),
        transcript: Some("Hello".into()),
        section: vec!["Abilities".into(), "Cast".into()],
        line_type: Some("ability-callout".into()),
        audio_url: "https://static.wikia.nocookie.net/valorant/images/a/ab/Line.mp3/revision/latest".into(),
        file_page_url: None,
        take: None,
        speaker_id: Some("sage".into()),
        clip_id: None,
    };
    let v = serde_json::to_value(&line).unwrap();
    assert_eq!(v["lineType"], "ability-callout");
    assert_eq!(v["speakerId"], "sage");
    assert_eq!(v["audioUrl"], line.audio_url);
    assert_eq!(v["clipId"], serde_json::Value::Null);
    let r = VoiceLineResult { line_id: "Line.mp3".into(), status: VoiceLineStatus::Skipped, clip_id: Some("c1".into()), error: None };
    assert_eq!(serde_json::to_value(&r).unwrap()["status"], "skipped");
    assert_eq!(serde_json::from_value::<VoiceLine>(v).unwrap(), line);
}

#[test]
fn update_progress_wire_format() {
    let p = UpdateProgress { phase: UpdatePhase::Downloading, downloaded: 1024, total: None };
    assert_eq!(serde_json::to_value(&p).unwrap(), serde_json::json!({"phase": "downloading", "downloaded": 1024, "total": null}));
    let info = UpdateInfo { version: "0.2.0".into(), current_version: "0.1.0".into(), notes: None, date: None };
    assert_eq!(serde_json::to_value(&info).unwrap()["currentVersion"], "0.1.0");
}

#[test]
fn clip_query_semantics_serialize() {
    let mut facets = BTreeMap::new();
    facets.insert(Facet::Agent, vec!["jett".to_string()]);
    facets.insert(Facet::LineType, vec!["ultimate".to_string()]);
    let q = ClipQuery { facets, ..Default::default() };
    let json = serde_json::to_value(&q).unwrap();
    assert_eq!(json["facets"]["agent"][0], "jett");
}

#[test]
fn pairing_uri() {
    let p = deck::PairingPayload {
        version: 1,
        hosts: vec!["192.168.1.20".into(), "10.0.0.5".into()],
        port: 47820,
        code: "ABCD2345".into(),
        cert_sha256: "ab".repeat(32),
        server_id: "srv_1".into(),
        server_name: "Gaming Rig".into(),
    };
    let uri = p.to_uri();
    assert!(uri.starts_with("sounder://pair?v=1&h=192.168.1.20,10.0.0.5&p=47820&c=ABCD2345&fp="));
    assert!(uri.ends_with("&id=srv_1&n=Gaming%20Rig"));
}

#[test]
fn builtin_profiles_have_unique_ids() {
    let profiles = builtin_profiles();
    let mut ids: Vec<_> = profiles.iter().map(|p| p.id.clone()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), profiles.len());
    assert!(profiles.iter().any(|p| p.id == VALORANT_PROFILE_ID && p.competitive));
}
