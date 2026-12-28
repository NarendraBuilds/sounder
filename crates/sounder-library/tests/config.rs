//! Presets, hotkeys, profiles and paired devices.

mod common;

use common::*;
use sounder_library::LibraryError;
use sounder_model::{
    ChainSpec, EffectSpec, GameBind, Hotkey, MacroStep, Preset, Profile, Trigger, builtin_profiles,
};

fn user_preset(name: &str) -> Preset {
    Preset {
        id: String::new(),
        name: name.into(),
        description: "desc".into(),
        emoji: String::new(),
        builtin: false,
        requires_gpu: false,
        chain: ChainSpec { effects: vec![EffectSpec::Gain { db: 3.0 }], wet: 0.8, output_gain_db: -2.0 },
    }
}

fn shortcut(accel: &str, steps: Vec<MacroStep>) -> Hotkey {
    Hotkey {
        id: String::new(),
        name: String::new(),
        enabled: true,
        profile_id: None,
        trigger: Trigger::Shortcut { accelerator: accel.into() },
        steps,
    }
}

fn profile(name: &str) -> Profile {
    Profile {
        id: String::new(),
        name: name.into(),
        emoji: String::new(),
        builtin: false,
        exe_names: vec!["Game.exe".into(), " game.exe ".into(), "".into()],
        preset_id: None,
        deck_page_id: None,
        competitive: true,
        game_binds: vec![GameBind { accelerator: "Q".into(), action: "Ability 1".into() }],
        setup_hint: None,
    }
}

// ---------- presets ----------

#[test]
fn builtin_presets_are_listed_and_read_only() {
    let t = open();
    let presets = t.presets().unwrap();
    let builtins: Vec<_> = presets.iter().filter(|p| p.builtin).collect();
    assert_eq!(builtins.len(), sounder_dsp::presets::BUILTIN_PRESET_IDS.len());
    let first = builtins[0].clone();
    assert_eq!(t.get_preset(&first.id).unwrap().as_ref(), Some(&first));
    assert!(t.get_preset("p_nope").unwrap().is_none());
    assert!(matches!(t.delete_preset(&first.id), Err(LibraryError::Invalid(_))));

    // Saving a built-in makes a user copy.
    let copy = t.save_preset(&first).unwrap();
    assert_ne!(copy.id, first.id);
    assert!(copy.id.starts_with("p_"));
    assert!(!copy.builtin);
    assert_eq!(copy.name, format!("{} (copy)", first.name));
    assert_eq!(t.get_preset(&first.id).unwrap().as_ref(), Some(&first), "built-in unchanged");
}

#[test]
fn user_preset_crud() {
    let t = open();
    let saved = t.save_preset(&user_preset("Mine")).unwrap();
    assert!(saved.id.starts_with("p_"));
    assert_eq!(saved.emoji, "🎙️");
    assert_eq!(t.get_preset(&saved.id).unwrap().as_ref(), Some(&saved));
    let v = t.version();
    t.save_preset(&saved).unwrap();
    assert_eq!(t.version(), v, "unchanged save does not bump");

    let mut edit = saved.clone();
    edit.name = "Renamed".into();
    edit.chain.wet = 7.0;
    edit.chain.output_gain_db = 99.0;
    let edited = t.save_preset(&edit).unwrap();
    assert_eq!(edited.chain.wet, 1.0, "wet clamped");
    assert_eq!(edited.chain.output_gain_db, 24.0, "gain clamped");
    assert_eq!(edited.id, saved.id);
    assert_eq!(t.presets().unwrap().iter().filter(|p| !p.builtin).count(), 1);

    let mut bad = user_preset("Bad");
    bad.chain.wet = f32::NAN;
    assert!(matches!(t.save_preset(&bad), Err(LibraryError::Invalid(_))));
    assert!(matches!(t.save_preset(&user_preset("  ")), Err(LibraryError::Invalid(_))));
    let mut unknown = user_preset("X");
    unknown.id = "p_unknown_user".into();
    assert!(matches!(t.save_preset(&unknown), Err(LibraryError::NotFound(_))));

    t.delete_preset(&saved.id).unwrap();
    assert!(t.get_preset(&saved.id).unwrap().is_none());
    assert!(matches!(t.delete_preset(&saved.id), Err(LibraryError::NotFound(_))));
}

#[test]
fn deleting_a_preset_clears_references() {
    let t = open();
    let preset = t.save_preset(&user_preset("Mine")).unwrap();
    let hk = t.save_hotkey(&shortcut("F13", vec![MacroStep::SetPreset { preset_id: preset.id.clone() }, MacroStep::ToggleFx])).unwrap();
    let mut p = profile("Game");
    p.preset_id = Some(preset.id.clone());
    let p = t.save_profile(&p).unwrap();
    t.delete_preset(&preset.id).unwrap();
    let hk = t.hotkeys().unwrap().into_iter().find(|h| h.id == hk.id).unwrap();
    assert_eq!(hk.steps, vec![MacroStep::ToggleFx]);
    let p = t.profiles().unwrap().into_iter().find(|x| x.id == p.id).unwrap();
    assert_eq!(p.preset_id, None);
}

// ---------- hotkeys ----------

#[test]
fn hotkey_crud_and_validation() {
    let t = open();
    let clip = add_clip(&t, "A", 500);
    let hk = t
        .save_hotkey(&shortcut(
            " CommandOrControl+Alt+1 ",
            vec![
                MacroStep::PlayClip { clip_id: clip.id.clone() },
                MacroStep::Wait { ms: 999_999 },
                MacroStep::SetSoundboardVolume { db: 100.0 },
            ],
        ))
        .unwrap();
    assert!(hk.id.starts_with("hk_"));
    assert_eq!(hk.trigger, Trigger::Shortcut { accelerator: "CommandOrControl+Alt+1".into() });
    assert!(!hk.name.is_empty(), "an empty name falls back to the trigger label");
    assert_eq!(hk.steps[1], MacroStep::Wait { ms: 60_000 });
    assert_eq!(hk.steps[2], MacroStep::SetSoundboardVolume { db: 12.0 });
    assert_eq!(t.hotkeys().unwrap(), vec![hk.clone()]);

    let mut edit = hk.clone();
    edit.name = "Play A".into();
    edit.trigger = Trigger::DoubleTap { accelerator: "F14".into(), window_ms: 5 };
    let edited = t.save_hotkey(&edit).unwrap();
    assert_eq!(edited.trigger, Trigger::DoubleTap { accelerator: "F14".into(), window_ms: 100 });
    let chord = t
        .save_hotkey(&Hotkey { trigger: Trigger::Chord { leader: "F15".into(), key: "1".into(), timeout_ms: 1 }, ..shortcut("x", vec![]) })
        .unwrap();
    assert_eq!(chord.trigger, Trigger::Chord { leader: "F15".into(), key: "1".into(), timeout_ms: 200 });

    assert!(matches!(t.save_hotkey(&shortcut("  ", vec![])), Err(LibraryError::Invalid(_))));
    assert!(matches!(
        t.save_hotkey(&shortcut("F1", vec![MacroStep::PlayClip { clip_id: "c_nope".into() }])),
        Err(LibraryError::Invalid(_))
    ));
    assert!(matches!(
        t.save_hotkey(&shortcut("F1", vec![MacroStep::PlayRandom { collection_id: "col_nope".into() }])),
        Err(LibraryError::Invalid(_))
    ));
    assert!(matches!(
        t.save_hotkey(&shortcut("F1", vec![MacroStep::SetPreset { preset_id: "p_nope".into() }])),
        Err(LibraryError::Invalid(_))
    ));
    assert!(matches!(t.save_hotkey(&shortcut("F1", vec![MacroStep::StopAll; 65])), Err(LibraryError::Invalid(_))));
    assert!(matches!(
        t.save_hotkey(&Hotkey { profile_id: Some("pr_nope".into()), ..shortcut("F1", vec![]) }),
        Err(LibraryError::Invalid(_))
    ));
    assert!(matches!(t.save_hotkey(&Hotkey { id: "hk_nope".into(), ..shortcut("F1", vec![]) }), Err(LibraryError::NotFound(_))));
    // Built-in presets and profiles are valid references.
    let builtin = sounder_dsp::presets::BUILTIN_PRESET_IDS[0].to_owned();
    t.save_hotkey(&Hotkey { profile_id: Some("pr_valorant".into()), ..shortcut("F2", vec![MacroStep::SetPreset { preset_id: builtin }]) })
        .unwrap();

    t.delete_hotkey(&hk.id).unwrap();
    assert!(matches!(t.delete_hotkey(&hk.id), Err(LibraryError::NotFound(_))));
    assert_eq!(t.hotkeys().unwrap().len(), 2);
}

#[test]
fn hotkey_label_reaches_the_clip_facets() {
    let t = open();
    let clip = add_clip(&t, "A", 500);
    let before = t.clip_facets(&clip);
    assert!(!before[&sounder_model::Facet::Status].contains(&"has-hotkey".to_owned()));
    t.save_hotkey(&shortcut("F13", vec![MacroStep::PlayClip { clip_id: clip.id.clone() }])).unwrap();
    let after = t.clip_facets(&clip);
    assert!(after[&sounder_model::Facet::Status].contains(&"has-hotkey".to_owned()));
}

// ---------- profiles ----------

#[test]
fn builtin_profiles_can_be_overridden_but_not_deleted() {
    let t = open();
    let profiles = t.profiles().unwrap();
    let builtins = builtin_profiles();
    assert_eq!(&profiles[..builtins.len()], &builtins[..]);
    let mut valorant = profiles.iter().find(|p| p.id == "pr_valorant").unwrap().clone();
    valorant.competitive = !valorant.competitive;
    valorant.exe_names.push("Extra.exe".into());
    let saved = t.save_profile(&valorant).unwrap();
    assert!(saved.builtin);
    assert_eq!(t.profiles().unwrap().into_iter().find(|p| p.id == "pr_valorant").unwrap(), saved);
    assert!(matches!(t.delete_profile(&"pr_valorant".to_owned()), Err(LibraryError::Invalid(_))));
    assert!(matches!(t.delete_profile(&"pr_default".to_owned()), Err(LibraryError::Invalid(_))));

    // Saving the original again restores it.
    let original = builtins.iter().find(|p| p.id == "pr_valorant").unwrap();
    t.save_profile(original).unwrap();
    assert_eq!(t.profiles().unwrap().into_iter().find(|p| p.id == "pr_valorant").as_ref(), Some(original));
}

#[test]
fn user_profile_crud_and_validation() {
    let t = open();
    let p = t.save_profile(&profile("Game")).unwrap();
    assert!(p.id.starts_with("pr_"));
    assert!(!p.builtin);
    assert_eq!(p.emoji, "🎮");
    assert_eq!(p.exe_names, vec!["Game.exe"], "trimmed, deduped case-insensitively, empties dropped");
    assert!(t.profiles().unwrap().contains(&p));

    let mut bad = profile("Bad");
    bad.preset_id = Some("p_nope".into());
    assert!(matches!(t.save_profile(&bad), Err(LibraryError::Invalid(_))));
    assert!(matches!(t.save_profile(&profile("   ")), Err(LibraryError::Invalid(_))));
    let mut unknown = profile("X");
    unknown.id = "pr_nope".into();
    assert!(matches!(t.save_profile(&unknown), Err(LibraryError::NotFound(_))));

    // Hotkeys scoped to a deleted profile become global and disabled.
    let hk = t.save_hotkey(&Hotkey { profile_id: Some(p.id.clone()), ..shortcut("F5", vec![MacroStep::StopAll]) }).unwrap();
    t.delete_profile(&p.id).unwrap();
    let hk = t.hotkeys().unwrap().into_iter().find(|h| h.id == hk.id).unwrap();
    assert_eq!(hk.profile_id, None);
    assert!(!hk.enabled);
    assert!(matches!(t.delete_profile(&p.id), Err(LibraryError::NotFound(_))));
}

// ---------- paired devices ----------

#[test]
fn device_tokens() {
    let t = open();
    let v = t.version();
    let (device, token) = t.add_paired_device("Pixel 8", "android 14").unwrap();
    assert!(device.id.starts_with("d_"));
    assert_eq!(device.name, "Pixel 8");
    assert_eq!(device.platform, "android 14");
    assert!(!device.connected);
    assert!(token.len() >= 40, "256-bit token: {token}");
    assert!(token.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'), "url-safe: {token}");
    assert_eq!(t.version(), v, "device operations do not bump the library version");

    assert!(t.verify_device_token(&device.id, &token).unwrap());
    assert!(!t.verify_device_token(&device.id, "wrong").unwrap());
    assert!(!t.verify_device_token(&device.id, "").unwrap());
    assert!(!t.verify_device_token(&"d_nope".to_owned(), &token).unwrap());
    let (other, other_token) = t.add_paired_device("Tablet", "android 13").unwrap();
    assert_ne!(token, other_token);
    assert!(!t.verify_device_token(&device.id, &other_token).unwrap());

    // The token itself is never stored.
    let db = std::fs::read(t.root().join("library.db")).unwrap();
    assert!(!db.windows(token.len()).any(|w| w == token.as_bytes()));

    assert_eq!(t.paired_devices().unwrap()[0].last_seen_at, None);
    t.touch_device(&device.id).unwrap();
    let devices = t.paired_devices().unwrap();
    assert_eq!(devices.len(), 2);
    assert!(devices.iter().find(|d| d.id == device.id).unwrap().last_seen_at.is_some());
    assert!(matches!(t.touch_device(&"d_nope".to_owned()), Err(LibraryError::NotFound(_))));

    t.remove_paired_device(&device.id).unwrap();
    assert!(!t.verify_device_token(&device.id, &token).unwrap());
    assert!(matches!(t.remove_paired_device(&device.id), Err(LibraryError::NotFound(_))));
    assert_eq!(t.paired_devices().unwrap().iter().map(|d| d.id.clone()).collect::<Vec<_>>(), vec![other.id]);
}
