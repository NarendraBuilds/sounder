//! Persistence, versioning, change notifications, concurrency, settings and audio output.

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use sounder_library::{Library, LibraryChange, LibraryError};
use sounder_model::{
    ChainSpec, ClipPatch, ClipQuery, ClipSettings, Collection, CollectionKind, Hotkey, MacroStep, Preset, Profile, Settings,
    Trigger, Visibility,
};

fn record(lib: &Library) -> Arc<Mutex<Vec<LibraryChange>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    lib.on_change(Box::new(move |c| sink.lock().unwrap().push(c.clone())));
    seen
}

fn take(seen: &Mutex<Vec<LibraryChange>>) -> Vec<LibraryChange> {
    std::mem::take(&mut *seen.lock().unwrap())
}

fn single(seen: &Mutex<Vec<LibraryChange>>) -> LibraryChange {
    let mut changes = take(seen);
    assert_eq!(changes.len(), 1, "{changes:?}");
    changes.remove(0)
}

#[test]
fn library_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Library>();
    assert_send_sync::<Arc<Library>>();
}

#[test]
fn reopening_keeps_data_and_version() {
    let dir = tempfile::tempdir().unwrap();
    let (clip_id, col_id, version) = {
        let lib = Library::open(dir.path()).unwrap();
        assert_eq!(lib.version(), 0, "a new library starts at version 0");
        let clip = add_clip(&lib, "Keep me", 400);
        lib.set_favorite(&clip.id, true).unwrap();
        let col = lib
            .save_collection(&Collection {
                id: String::new(),
                name: "Col".into(),
                emoji: String::new(),
                sort: 0,
                on_deck: true,
                kind: CollectionKind::Manual { clip_ids: vec![clip.id.clone()] },
            })
            .unwrap();
        lib.save_hotkey(&Hotkey {
            id: String::new(),
            name: "k".into(),
            enabled: true,
            profile_id: None,
            trigger: Trigger::Shortcut { accelerator: "F7".into() },
            steps: vec![MacroStep::PlayClip { clip_id: clip.id.clone() }],
        })
        .unwrap();
        lib.add_paired_device("Phone", "android").unwrap();
        assert!(lib.version() >= 4);
        (clip.id, col.id, lib.version())
    };
    for _ in 0..2 {
        let lib = Library::open(dir.path()).unwrap();
        assert_eq!(lib.version(), version, "the version is persisted");
        let clip = lib.get_clip(&clip_id).unwrap().expect("clip survives a reopen");
        assert!(clip.is_favorite);
        assert_eq!(lib.collection_clip_ids(&col_id, &Visibility::default()).unwrap(), vec![clip_id.clone()]);
        assert_eq!(lib.hotkeys().unwrap().len(), 1);
        assert_eq!(lib.paired_devices().unwrap().len(), 1);
        assert!(!lib.playback_buffer(&clip_id).unwrap().is_empty());
    }
    let lib = Library::open(dir.path()).unwrap();
    lib.update_clip(&clip_id, &ClipPatch { name: Some("Renamed".into()), ..ClipPatch::default() }).unwrap();
    assert_eq!(lib.version(), version + 1, "versions keep increasing after a reopen");
}

#[test]
fn open_fails_cleanly_on_a_corrupt_database() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("library.db"), vec![0x5au8; 8192]).unwrap();
    assert!(Library::open(dir.path()).is_err());
}

#[test]
fn change_notifications_describe_each_mutation() {
    let t = open();
    let seen = record(&t);

    let a = add_clip(&t, "A", 400);
    let c = single(&seen);
    assert_eq!(c.version, t.version());
    assert_eq!(c.upserted, vec![a.id.clone()]);
    assert!(c.deleted.is_empty());

    t.update_clip(&a.id, &ClipPatch { name: Some("A2".into()), ..ClipPatch::default() }).unwrap();
    let c = single(&seen);
    assert_eq!(c.upserted, vec![a.id.clone()]);
    assert!(!c.hotkeys_changed && !c.presets_changed && !c.profiles_changed);

    t.set_favorite(&a.id, true).unwrap();
    let c = single(&seen);
    assert_eq!(c.upserted, vec![a.id.clone()]);
    assert!(c.pages_changed, "favorites change the deck pages");

    t.save_collection(&Collection {
        id: String::new(),
        name: "Col".into(),
        emoji: String::new(),
        sort: 0,
        on_deck: true,
        kind: CollectionKind::Manual { clip_ids: vec![a.id.clone()] },
    })
    .unwrap();
    assert!(single(&seen).pages_changed);

    let hk = t
        .save_hotkey(&Hotkey {
            id: String::new(),
            name: "k".into(),
            enabled: true,
            profile_id: None,
            trigger: Trigger::Shortcut { accelerator: "F7".into() },
            steps: vec![MacroStep::PlayClip { clip_id: a.id.clone() }],
        })
        .unwrap();
    let c = single(&seen);
    assert!(c.hotkeys_changed);
    assert!(c.upserted.contains(&a.id), "the clip's hotkey label changed");

    t.save_preset(&Preset {
        id: String::new(),
        name: "P".into(),
        description: String::new(),
        emoji: String::new(),
        builtin: false,
        requires_gpu: false,
        chain: ChainSpec::default(),
    })
    .unwrap();
    assert!(single(&seen).presets_changed);

    t.save_profile(&Profile {
        id: String::new(),
        name: "Game".into(),
        emoji: String::new(),
        builtin: false,
        exe_names: vec![],
        preset_id: None,
        deck_page_id: None,
        competitive: false,
        game_binds: vec![],
        setup_hint: None,
    })
    .unwrap();
    assert!(single(&seen).profiles_changed);

    // Not notified: plays, devices, no-ops and failures.
    let v = t.version();
    t.record_play(&a.id).unwrap();
    t.add_paired_device("Phone", "android").unwrap();
    t.set_favorite(&a.id, true).unwrap();
    t.delete_clips(&["c_nope".into()]).unwrap();
    assert!(t.update_clip(&a.id, &ClipPatch { name: Some(" ".into()), ..ClipPatch::default() }).is_err());
    assert!(t.save_hotkey(&Hotkey { id: "hk_nope".into(), ..t.hotkeys().unwrap()[0].clone() }).is_err());
    assert_eq!(t.version(), v);
    assert!(take(&seen).is_empty());

    t.delete_clips(std::slice::from_ref(&a.id)).unwrap();
    let c = single(&seen);
    assert_eq!(c.deleted, vec![a.id.clone()]);
    assert!(c.hotkeys_changed, "the hotkey lost its step");
    assert!(c.pages_changed);
    assert_eq!(c.version, v + 1);
    t.delete_hotkey(&hk.id).unwrap();
    assert!(single(&seen).hotkeys_changed);
}

#[test]
fn listeners_can_call_back_into_the_library_and_panics_are_contained() {
    let t = open();
    let weak = Arc::downgrade(&t.lib);
    let names = Arc::new(Mutex::new(Vec::new()));
    let sink = names.clone();
    t.on_change(Box::new(|_| panic!("a broken listener")));
    t.on_change(Box::new(move |change| {
        let Some(lib) = weak.upgrade() else { return };
        for id in &change.upserted {
            if let Ok(Some(clip)) = lib.get_clip(id) {
                sink.lock().unwrap().push(clip.name);
            }
        }
        // Reads and plays from inside a listener must not deadlock.
        let _ = lib.query(&ClipQuery::default(), &Visibility::default());
        let _ = lib.version();
    }));
    let a = add_clip(&t, "Inside", 300);
    t.update_clip(&a.id, &ClipPatch { name: Some("Renamed".into()), ..ClipPatch::default() }).unwrap();
    assert_eq!(*names.lock().unwrap(), vec!["Inside".to_owned(), "Renamed".to_owned()]);
}

#[test]
fn concurrent_imports_and_reads() {
    let t = open();
    let seen = record(&t);
    let threads: Vec<_> = (0..8)
        .map(|n| {
            let lib = t.lib.clone();
            std::thread::spawn(move || {
                let mut ids = Vec::new();
                for i in 0..5 {
                    let clip = add_clip(&lib, &format!("T{n} clip {i}"), 300);
                    lib.record_play(&clip.id).unwrap();
                    assert!(lib.get_clip(&clip.id).unwrap().is_some());
                    let _ = lib.query(&ClipQuery { text: Some("clip".into()), ..ClipQuery::default() }, &Visibility::default()).unwrap();
                    let _ = lib.playback_buffer(&clip.id).unwrap();
                    ids.push(clip.id);
                }
                ids
            })
        })
        .collect();
    let mut all_ids: Vec<String> = threads.into_iter().flat_map(|h| h.join().unwrap()).collect();
    all_ids.sort();
    all_ids.dedup();
    assert_eq!(all_ids.len(), 40);
    assert_eq!(t.all_clips().unwrap().len(), 40);
    assert_eq!(t.version(), 40);
    let mut versions: Vec<u64> = take(&seen).iter().map(|c| c.version).collect();
    versions.sort();
    assert_eq!(versions, (1..=40).collect::<Vec<_>>(), "every import got its own version");
}

#[test]
fn settings_round_trip_and_corrupt_backup() {
    let t = open();
    assert_eq!(t.load_settings(), Settings::default(), "no file gives defaults");
    let mut s = Settings::default();
    s.library.show_explicit = true;
    s.library.target_lufs = -16.0;
    s.deck.port = 41_000;
    s.deck.server_name = Some("Desk".into());
    t.save_settings(&s).unwrap();
    assert_eq!(t.load_settings(), s);
    let leftovers: Vec<_> = std::fs::read_dir(t.root()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(leftovers.iter().all(|n| !n.to_string_lossy().ends_with(".tmp")), "{leftovers:?}");
    let path = t.root().join("settings.json");
    std::fs::write(&path, b"{ definitely broken").unwrap();
    assert_eq!(t.load_settings(), Settings::default());
    assert_eq!(std::fs::read(t.root().join("settings.json.bak")).unwrap(), b"{ definitely broken");
    assert!(!path.exists());
    t.save_settings(&s).unwrap();
    assert_eq!(t.load_settings(), s);
}

#[test]
fn playback_buffer_follows_clip_settings() {
    let t = open();
    let clip = add_clip(&t, "Tone", 2000);
    let full = t.playback_buffer(&clip.id).unwrap();
    assert_eq!(full.len(), 96_000);
    assert!(Arc::ptr_eq(&full, &t.playback_buffer(&clip.id).unwrap()), "second call is served from the cache");

    let trimmed = ClipSettings { start_ms: 500, end_ms: Some(1500), ..clip.settings.clone() };
    t.update_clip(&clip.id, &ClipPatch { settings: Some(trimmed.clone()), ..ClipPatch::default() }).unwrap();
    let cut = t.playback_buffer(&clip.id).unwrap();
    assert_eq!(cut.len(), 48_000, "edits invalidate the cached buffer");

    let quieter = ClipSettings { volume_db: -6.0, ..trimmed };
    t.update_clip(&clip.id, &ClipPatch { settings: Some(quieter), ..ClipPatch::default() }).unwrap();
    let quiet = t.playback_buffer(&clip.id).unwrap();
    let peak = |b: &[f32]| b.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let ratio = peak(&quiet) / peak(&cut);
    assert!((0.45..0.56).contains(&ratio), "-6 dB is about half the amplitude: {ratio}");
    assert!(matches!(t.playback_buffer("c_nope"), Err(LibraryError::NotFound(_))));
}

#[test]
fn a_tiny_cache_still_plays_everything() {
    let t = open();
    let mut s = Settings::default();
    s.library.audio_cache_mb = 0;
    t.save_settings(&s).unwrap();
    let clips: Vec<_> = (0..3).map(|i| add_clip(&t, &format!("C{i}"), 1000)).collect();
    for _ in 0..2 {
        for clip in &clips {
            assert_eq!(t.playback_buffer(&clip.id).unwrap().len(), 48_000);
        }
    }
    s.library.audio_cache_mb = 1;
    t.save_settings(&s).unwrap();
    for clip in &clips {
        assert_eq!(t.playback_buffer(&clip.id).unwrap().len(), 48_000);
    }
}

#[test]
fn missing_audio_file_is_not_found() {
    let t = open();
    let clip = add_clip(&t, "Gone", 300);
    std::fs::remove_file(t.clip_path(&clip.id).unwrap()).unwrap();
    assert!(matches!(t.playback_buffer(&clip.id), Err(LibraryError::NotFound(_))));
    assert!(matches!(t.waveform(&clip.id, 10), Err(LibraryError::NotFound(_))));
}

#[test]
fn render_wav_output() {
    let t = open();
    let clip = add_clip(&t, "Tone", 1000);
    let wav = t.render_wav(&clip.id, 48_000, None).unwrap();
    let reader = hound::WavReader::new(std::io::Cursor::new(&wav)).unwrap();
    let spec = reader.spec();
    assert_eq!((spec.channels, spec.sample_rate, spec.bits_per_sample), (1, 48_000, 16));
    assert_eq!(spec.sample_format, hound::SampleFormat::Int);
    assert_eq!(reader.len(), 48_000);

    let short = t.render_wav(&clip.id, 48_000, Some(250)).unwrap();
    let mut reader = hound::WavReader::new(std::io::Cursor::new(&short)).unwrap();
    assert_eq!(reader.len(), 12_000);
    let samples: Vec<i16> = reader.samples::<i16>().map(Result::unwrap).collect();
    assert!(samples.last().unwrap().abs() < 200, "faded out at the cut: {}", samples.last().unwrap());
    // max_ms longer than the clip changes nothing.
    assert_eq!(t.render_wav(&clip.id, 48_000, Some(60_000)).unwrap(), wav);

    for rate in [8_000, 22_050, 192_000] {
        let out = t.render_wav(&clip.id, rate, None).unwrap();
        assert_eq!(hound::WavReader::new(std::io::Cursor::new(&out)).unwrap().spec().sample_rate, rate);
    }
    for rate in [0, 7_999, 192_001] {
        assert!(matches!(t.render_wav(&clip.id, rate, None), Err(LibraryError::Invalid(_))), "{rate}");
    }
    assert!(matches!(t.render_wav("c_nope", 48_000, None), Err(LibraryError::NotFound(_))));
}

#[test]
fn waveform_of_the_source() {
    let t = open();
    let clip = add_clip(&t, "Tone", 1000);
    assert!(t.waveform(&clip.id, 0).unwrap().is_empty());
    let peaks = t.waveform(&clip.id, 100).unwrap();
    assert!(!peaks.is_empty() && peaks.len() <= 100, "{}", peaks.len());
    assert!(peaks.iter().all(|p| (0.0..=1.0).contains(p)));
    assert!(peaks.iter().any(|p| *p > 0.3), "the tone is visible");
    assert!(t.waveform(&clip.id, usize::MAX).unwrap().len() <= 100_000);

    // Trimming does not change the waveform (the editor shows the whole file).
    let trimmed = ClipSettings { start_ms: 200, end_ms: Some(400), ..clip.settings.clone() };
    t.update_clip(&clip.id, &ClipPatch { settings: Some(trimmed), ..ClipPatch::default() }).unwrap();
    assert_eq!(t.waveform(&clip.id, 100).unwrap(), peaks);
    assert!(matches!(t.waveform("c_nope", 10), Err(LibraryError::NotFound(_))));
}

#[test]
fn clip_paths() {
    let t = open();
    let clip = add_clip(&t, "A", 300);
    let path = t.clip_path(&clip.id).unwrap();
    assert!(path.starts_with(t.clips_dir()));
    assert!(path.is_file());
    assert_eq!(t.clips_dir(), t.root().join("clips"));
    assert_eq!(t.root(), t.dir.path());
    assert!(matches!(t.clip_path("c_nope"), Err(LibraryError::NotFound(_))));
}
