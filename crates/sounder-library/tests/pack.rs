//! `.sounderpack` export and import.

mod common;

use std::io::Write;
use std::path::Path;

use common::*;
use sha2::{Digest, Sha256};
use sounder_library::LibraryError;
use sounder_model::{
    ClipPatch, ClipSettings, ContentRating, Facet, ImportOptions, License, LoudnessProfile, PlaybackMode,
};
use zip::write::SimpleFileOptions;

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Write a zip with the given `(name, bytes)` entries.
fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let file = std::fs::File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    for (name, bytes) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

fn manifest(clips: serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "format": "sounderpack", "version": 1, "exportedAt": 0, "clips": clips })).unwrap()
}

#[test]
fn round_trip_preserves_metadata() {
    let src = open();
    let mut opts = ImportOptions {
        name: Some("Jett Ult".into()),
        auto_tag: false,
        trim_silence: false,
        source_id: "myinstants".into(),
        source_url: Some("https://example.com/jett".into()),
        license: License::CcBy,
        attribution: Some("Riot".into()),
        ..ImportOptions::default()
    };
    opts.tags.insert(Facet::Agent, vec!["jett".into()]);
    opts.tags.insert(Facet::Custom, vec!["clutch".into()]);
    let a = expect_clip(src.import_samples("a", &sine(300.0, 3000, 48_000, 0.4), 48_000, &opts));
    let settings = ClipSettings {
        volume_db: -3.0,
        start_ms: 500,
        end_ms: Some(2500),
        playback_mode: PlaybackMode::Loop,
        emoji: "🗡️".into(),
        color: "#112233".into(),
        ..ClipSettings::default()
    };
    let a = src
        .update_clip(
            &a.id,
            &ClipPatch {
                settings: Some(settings),
                content_rating: Some(ContentRating::Mild),
                loudness_profile: Some(LoudnessProfile::Loud),
                misleading: Some(true),
                transcript: Some("watch this".into()),
                ..ClipPatch::default()
            },
        )
        .unwrap();
    let b = add_clip(&src, "Bonk", 700);
    let pack = src.dir.path().join("my.sounderpack");
    src.export_pack(&[a.id.clone(), b.id.clone(), a.id.clone()], &pack).unwrap();
    assert!(pack.exists());
    // No temp file is left next to the pack.
    let siblings: Vec<_> = std::fs::read_dir(src.dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(siblings.iter().all(|n| !n.to_string_lossy().ends_with(".tmp")), "{siblings:?}");

    let dst = open();
    let results = dst.import_pack(&pack).unwrap();
    assert_eq!(results.len(), 2, "duplicate ids are exported once");
    for r in &results {
        assert!(r.error.is_none(), "{:?}", r.error);
        assert!(r.input.starts_with(&pack.display().to_string()), "{}", r.input);
    }
    let imported = results[0].clip.clone().unwrap();
    assert_ne!(imported.id, a.id, "imports get new ids");
    assert_eq!(imported.name, "Jett Ult");
    assert_eq!(imported.tags, a.tags);
    assert_eq!(imported.settings, a.settings);
    assert_eq!(imported.duration_ms, 2000);
    assert_eq!(imported.content_rating, ContentRating::Mild);
    assert_eq!(imported.loudness_profile, LoudnessProfile::Loud);
    assert!(imported.misleading);
    assert_eq!(imported.transcript.as_deref(), Some("watch this"));
    let prov = imported.provenance.as_ref().unwrap();
    let orig = a.provenance.as_ref().unwrap();
    assert_eq!((&prov.source_id, &prov.source_url, prov.license, &prov.attribution), (&orig.source_id, &orig.source_url, orig.license, &orig.attribution));
    assert!(!imported.is_favorite);
    assert_eq!(imported.play_count, 0);
    // The audio is copied byte for byte.
    assert_eq!(std::fs::read(dst.clip_path(&imported.id).unwrap()).unwrap(), std::fs::read(src.clip_path(&a.id).unwrap()).unwrap());
    assert_eq!(results[1].clip.as_ref().unwrap().name, "Bonk");
    assert_eq!(dst.all_clips().unwrap().len(), 2);

    // Importing the same pack again skips the duplicates.
    let again = dst.import_pack(&pack).unwrap();
    assert_eq!(again.len(), 2);
    for r in &again {
        assert!(r.error.is_none());
        assert!(r.warnings.iter().any(|w| w.starts_with("skipped:")), "{:?}", r.warnings);
    }
    assert_eq!(again[0].clip.as_ref().unwrap().id, imported.id, "the existing clip is returned");
    assert_eq!(dst.all_clips().unwrap().len(), 2);
}

#[test]
fn export_errors() {
    let t = open();
    let a = add_clip(&t, "A", 300);
    let dest = t.dir.path().join("x.sounderpack");
    assert!(matches!(t.export_pack(&[], &dest), Err(LibraryError::Invalid(_))));
    assert!(matches!(t.export_pack(&["c_nope".into()], &dest), Err(LibraryError::NotFound(_))));
    assert!(matches!(t.export_pack(std::slice::from_ref(&a.id), t.dir.path()), Err(LibraryError::Invalid(_))));
    assert!(!dest.exists());

    // A missing audio file fails the export and leaves no partial pack.
    std::fs::remove_file(t.clip_path(&a.id).unwrap()).unwrap();
    assert!(matches!(t.export_pack(std::slice::from_ref(&a.id), &dest), Err(LibraryError::NotFound(_))));
    assert!(!dest.exists());
    let leftovers: Vec<_> = std::fs::read_dir(t.dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(leftovers.iter().all(|n| !n.to_string_lossy().ends_with(".tmp")), "{leftovers:?}");
}

#[test]
fn export_replaces_an_existing_file() {
    let t = open();
    let a = add_clip(&t, "A", 300);
    let dest = t.dir.path().join("x.sounderpack");
    std::fs::write(&dest, b"old").unwrap();
    t.export_pack(std::slice::from_ref(&a.id), &dest).unwrap();
    let other = open();
    assert_eq!(other.import_pack(&dest).unwrap().len(), 1);
}

#[test]
fn unreadable_packs_fail_the_whole_import() {
    let t = open();
    let dir = t.dir.path();
    assert!(matches!(t.import_pack(&dir.join("missing.sounderpack")), Err(LibraryError::NotFound(_))));

    let garbage = dir.join("garbage.sounderpack");
    std::fs::write(&garbage, b"this is not a zip file").unwrap();
    assert!(matches!(t.import_pack(&garbage), Err(LibraryError::Invalid(_))));

    let no_manifest = dir.join("nomanifest.sounderpack");
    write_zip(&no_manifest, &[("audio/a.wav", b"x")]);
    assert!(matches!(t.import_pack(&no_manifest), Err(LibraryError::Invalid(_))));

    let bad_json = dir.join("badjson.sounderpack");
    write_zip(&bad_json, &[("pack.json", b"{ nope")]);
    assert!(matches!(t.import_pack(&bad_json), Err(LibraryError::Invalid(_))));

    let wrong_format = dir.join("format.sounderpack");
    write_zip(&wrong_format, &[("pack.json", br#"{"format":"other","version":1,"clips":[]}"#)]);
    assert!(matches!(t.import_pack(&wrong_format), Err(LibraryError::Invalid(_))));

    let newer = dir.join("newer.sounderpack");
    write_zip(&newer, &[("pack.json", br#"{"format":"sounderpack","version":2,"clips":[]}"#)]);
    let err = t.import_pack(&newer).unwrap_err();
    assert!(matches!(err, LibraryError::Invalid(_)));
    assert!(err.to_string().contains("version 2"), "{err}");

    let empty = dir.join("empty.sounderpack");
    write_zip(&empty, &[("pack.json", &manifest(serde_json::json!([])))]);
    assert!(t.import_pack(&empty).unwrap().is_empty());
    assert!(t.all_clips().unwrap().is_empty());
}

#[test]
fn bad_entries_fail_only_their_clip() {
    let t = open();
    let good = wav_bytes(&sine(350.0, 500, 48_000, 0.4), 48_000, 1);
    let other = wav_bytes(&sine(360.0, 500, 48_000, 0.4), 48_000, 1);
    let clips = serde_json::json!([
        { "name": "Good", "file": "audio/good.wav", "sha256": sha256_hex(&good),
          "tags": { "mood": ["funny"], "noSuchFacet": ["x"], "length": ["long"] } },
        { "name": "Corrupt", "file": "audio/other.wav", "sha256": sha256_hex(b"something else") },
        { "name": "Escape", "file": "audio/../../evil.wav" },
        { "name": "Missing", "file": "audio/missing.wav" },
        { "name": "Not audio", "file": "audio/text.wav" },
        { "name": 42, "file": "audio/good.wav" },
        { "file": "audio/other.wav" }
    ]);
    let pack = t.dir.path().join("mixed.sounderpack");
    write_zip(
        &pack,
        &[
            ("audio/good.wav", &good),
            ("audio/other.wav", &other),
            ("audio/text.wav", b"plain text, not audio"),
            ("pack.json", &manifest(clips)),
        ],
    );
    let results = t.import_pack(&pack).unwrap();
    assert_eq!(results.len(), 7);

    let good_clip = results[0].clip.as_ref().expect("good clip imports");
    assert_eq!(good_clip.name, "Good");
    assert_eq!(good_clip.tags.get(&Facet::Mood), Some(&vec!["funny".to_owned()]));
    assert!(!good_clip.tags.contains_key(&Facet::Length));
    assert!(results[0].warnings.iter().any(|w| w.contains("noSuchFacet")), "{:?}", results[0].warnings);
    assert!(results[0].input.ends_with("#Good"));

    assert!(results[1].error.as_deref().unwrap().contains("checksum"), "{:?}", results[1].error);
    assert!(results[2].error.as_deref().unwrap().contains("invalid audio entry name"), "{:?}", results[2].error);
    assert!(results[3].error.as_deref().unwrap().contains("missing"), "{:?}", results[3].error);
    assert!(results[4].error.is_some(), "undecodable audio fails its clip");
    assert!(results[5].error.as_deref().unwrap().contains("invalid clip entry"), "{:?}", results[5].error);
    assert!(results[5].input.ends_with("#6"), "{}", results[5].input);

    // No sha256 means no checksum check; a missing name comes from the file name.
    let unnamed = results[6].clip.as_ref().expect("unnamed clip imports");
    assert_eq!(unnamed.name, "other");
    assert_eq!(t.all_clips().unwrap().len(), 2);
    assert!(!t.dir.path().join("evil.wav").exists());
}

#[test]
fn bad_settings_in_a_pack_are_reset_with_a_warning() {
    let t = open();
    let audio = wav_bytes(&sine(370.0, 1000, 48_000, 0.4), 48_000, 1);
    let clips = serde_json::json!([
        { "name": "Weird", "file": "audio/w.wav", "settings": { "startMs": 900, "endMs": 100 } }
    ]);
    let pack = t.dir.path().join("weird.sounderpack");
    write_zip(&pack, &[("audio/w.wav", &audio), ("pack.json", &manifest(clips))]);
    let results = t.import_pack(&pack).unwrap();
    let clip = results[0].clip.as_ref().unwrap_or_else(|| panic!("{:?}", results[0].error));
    assert_eq!(clip.settings.start_ms, 0);
    assert_eq!(clip.settings.end_ms, None);
    assert!(!results[0].warnings.is_empty());
}
