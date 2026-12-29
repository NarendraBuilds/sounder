//! Import pipeline: formats, validation errors, analysis fields, auto-tags, file storage.

mod common;

use common::*;
use sounder_model::{ContentRating, Facet, ImportOptions, License, LoudnessProfile};

#[test]
fn imports_mono_wav_file() {
    let t = open();
    let src = t.dir.path().join("vine_boom.wav");
    write_wav(&src, &sine(440.0, 1500, 48_000, 0.5), 48_000, 1);
    let opts = ImportOptions { auto_tag: false, ..ImportOptions::default() };
    let result = t.import_file(&src, &opts);
    assert_eq!(result.input, src.display().to_string());
    let clip = expect_clip(result);
    assert!(clip.id.starts_with("c_"), "{}", clip.id);
    assert_eq!(clip.name, "vine boom", "name comes from the file name");
    assert_eq!(clip.source_sample_rate, 48_000);
    assert_eq!(clip.source_channels, 1);
    assert_eq!(clip.source_duration_ms, 1500);
    assert_eq!(clip.duration_ms, 1500);
    assert_eq!(clip.play_count, 0);
    assert!(!clip.is_favorite);
    assert!(clip.created_at > 0);
    let prov = clip.provenance.as_ref().expect("provenance");
    assert_eq!(prov.source_id, "local");
    assert_eq!(prov.license, License::PersonalUse);

    // The original is stored under clips/<id>.<ext> byte for byte.
    assert_eq!(clip.file_name, format!("{}.wav", clip.id));
    let stored = t.clip_path(&clip.id).unwrap();
    assert_eq!(stored, t.clips_dir().join(&clip.file_name));
    assert_eq!(std::fs::read(&stored).unwrap(), std::fs::read(&src).unwrap());
    assert_eq!(t.get_clip(&clip.id).unwrap().as_ref(), Some(&clip));
}

#[test]
fn imports_stereo_and_44k_sources() {
    let t = open();
    let left = sine(330.0, 2000, 44_100, 0.5);
    let interleaved: Vec<f32> = left.iter().flat_map(|s| [*s, -*s * 0.5]).collect();
    let bytes = wav_bytes(&interleaved, 44_100, 2);
    let clip = expect_clip(t.import_bytes("stereo.wav", &bytes, &plain_opts("Stereo")));
    assert_eq!(clip.source_channels, 2);
    assert_eq!(clip.source_sample_rate, 44_100);
    assert_eq!(clip.source_duration_ms, 2000);
    assert_eq!(clip.duration_ms, 2000);
    assert_eq!(clip.name, "Stereo");
    // The playback buffer is mono and non-empty.
    let buf = t.playback_buffer(&clip.id).unwrap();
    assert!(!buf.is_empty());
    assert!(buf.iter().all(|s| s.is_finite()));
}

#[test]
fn imports_raw_samples_as_wav() {
    let t = open();
    let samples = sine(500.0, 800, 22_050, 0.3);
    let clip = expect_clip(t.import_samples("Recording", &samples, 22_050, &plain_opts("Recording")));
    assert_eq!(clip.file_name, format!("{}.wav", clip.id));
    assert_eq!(clip.source_sample_rate, 22_050);
    assert_eq!(clip.source_duration_ms, 800);
    let reader = hound::WavReader::open(t.clip_path(&clip.id).unwrap()).unwrap();
    assert_eq!(reader.spec().channels, 1);
    assert_eq!(reader.spec().sample_rate, 22_050);
    assert_eq!(reader.len() as usize, samples.len());
}

#[test]
fn rejects_garbage_and_empty_input() {
    let t = open();
    let garbage = t.import_bytes("noise.mp3", b"definitely not audio data at all, just text", &plain_opts("x"));
    assert!(garbage.clip.is_none());
    assert!(garbage.error.as_deref().unwrap().contains("decode"), "{:?}", garbage.error);
    let empty = t.import_bytes("empty.wav", b"", &plain_opts("x"));
    assert!(empty.error.is_some());
    let missing = t.import_file(&t.dir.path().join("nope.wav"), &ImportOptions::default());
    assert!(missing.error.is_some());
    let dir = t.import_file(t.dir.path(), &ImportOptions::default());
    assert!(dir.error.is_some());
    assert!(t.all_clips().unwrap().is_empty());
    // Failed imports leave no files behind.
    assert_eq!(std::fs::read_dir(t.clips_dir()).unwrap().count(), 0);
}

#[test]
fn opus_fails_with_ffmpeg_hint() {
    let t = open();
    let mut fake = b"OggS".to_vec();
    fake.extend_from_slice(&[0u8; 60]);
    let r = t.import_bytes("voice.opus", &fake, &plain_opts("voice"));
    let err = r.error.expect("opus must fail");
    assert!(err.to_lowercase().contains("opus"), "{err}");
    assert!(err.contains("ffmpeg"), "{err}");
}

#[test]
fn rejects_audio_longer_than_ten_minutes() {
    let t = open();
    let rate = 8_000;
    let too_long = vec![0.1f32; (rate * 601) as usize];
    let r = t.import_samples("long", &too_long, rate, &plain_opts("long"));
    assert!(r.error.as_deref().unwrap().contains("10 minutes"), "{:?}", r.error);

    let path = t.dir.path().join("long.wav");
    write_wav(&path, &too_long, rate, 1);
    let r = t.import_file(&path, &plain_opts("long"));
    assert!(r.error.is_some(), "long file must be rejected");
    assert!(t.all_clips().unwrap().is_empty());
}

#[test]
fn rejects_files_over_100_mb() {
    let t = open();
    let path = t.dir.path().join("huge.wav");
    let f = std::fs::File::create(&path).unwrap();
    f.set_len(100 * 1024 * 1024 + 1).unwrap();
    drop(f);
    let r = t.import_file(&path, &plain_opts("huge"));
    assert!(r.error.as_deref().unwrap().contains("100 MB"), "{:?}", r.error);
}

#[test]
fn rejects_bad_sample_rates_and_empty_samples() {
    let t = open();
    assert!(t.import_samples("x", &[0.1; 100], 0, &plain_opts("x")).error.is_some());
    assert!(t.import_samples("x", &[0.1; 100], 1_000_000, &plain_opts("x")).error.is_some());
    assert!(t.import_samples("x", &[], 48_000, &plain_opts("x")).error.is_some());
}

#[test]
fn non_finite_samples_are_sanitized() {
    let t = open();
    let mut samples = sine(300.0, 500, 48_000, 0.5);
    samples[10] = f32::NAN;
    samples[20] = f32::INFINITY;
    samples[30] = 7.0;
    let clip = expect_clip(t.import_samples("weird", &samples, 48_000, &plain_opts("weird")));
    let buf = t.playback_buffer(&clip.id).unwrap();
    assert!(buf.iter().all(|s| s.is_finite() && s.abs() <= 1.5));
}

#[test]
fn normalization_can_be_disabled() {
    let t = open();
    let loud = sine(200.0, 1000, 48_000, 1.0);
    let off = ImportOptions { normalize: false, ..plain_opts("off") };
    let clip = expect_clip(t.import_samples("off", &loud, 48_000, &off));
    assert_eq!(clip.norm_gain_db, 0.0);
    let on = expect_clip(t.import_samples("on", &sine(201.0, 1000, 48_000, 1.0), 48_000, &plain_opts("on")));
    assert!(on.norm_gain_db.is_finite());
    assert!(on.norm_gain_db <= 0.0, "a full-scale clip is never boosted: {}", on.norm_gain_db);
    assert!(on.peak_dbtp.is_some());
}

#[test]
fn trim_disabled_keeps_full_range() {
    let t = open();
    let mut samples = vec![0.0f32; 24_000];
    samples.extend(sine(440.0, 1000, 48_000, 0.5));
    samples.extend(vec![0.0f32; 24_000]);
    let clip = expect_clip(t.import_samples("padded", &samples, 48_000, &plain_opts("padded")));
    assert_eq!(clip.settings.start_ms, 0);
    assert_eq!(clip.settings.end_ms, None);
    assert_eq!(clip.duration_ms, 2000);
}

#[test]
fn clipping_produces_a_warning() {
    let t = open();
    let mut samples = sine(100.0, 500, 48_000, 0.5);
    for s in samples.iter_mut().skip(1000).take(10) {
        *s = 1.0;
    }
    let r = t.import_samples("clipped", &samples, 48_000, &plain_opts("clipped"));
    assert!(r.error.is_none());
    assert!(r.warnings.iter().any(|w| w.contains("clipped")), "{:?}", r.warnings);
}

#[test]
fn options_set_name_tags_emoji_color_and_provenance() {
    let t = open();
    let mut opts = ImportOptions {
        name: Some("  My   Clip  ".into()),
        emoji: Some("💥".into()),
        color: Some("#ABC".into()),
        source_id: "myinstants".into(),
        source_url: Some("https://example.com/x".into()),
        license: License::CcBy,
        attribution: Some("Someone".into()),
        auto_tag: false,
        ..ImportOptions::default()
    };
    opts.tags.insert(Facet::Custom, vec!["My Tag".into()]);
    opts.tags.insert(Facet::Length, vec!["long".into()]); // derived: ignored
    let clip = expect_clip(t.import_samples("x", &sine(250.0, 400, 48_000, 0.3), 48_000, &opts));
    assert_eq!(clip.name, "My Clip");
    assert_eq!(clip.settings.emoji, "💥");
    assert_eq!(clip.settings.color, "#aabbcc");
    assert!(!clip.tags.contains_key(&Facet::Length));
    assert_eq!(clip.tags.get(&Facet::Custom).map(Vec::len), Some(1));
    let prov = clip.provenance.unwrap();
    assert_eq!(prov.source_id, "myinstants");
    assert_eq!(prov.source_url.as_deref(), Some("https://example.com/x"));
    assert_eq!(prov.license, License::CcBy);
    assert_eq!(prov.attribution.as_deref(), Some("Someone"));

    let bad = ImportOptions { color: Some("red".into()), ..plain_opts("bad color") };
    let r = t.import_samples("y", &sine(251.0, 400, 48_000, 0.3), 48_000, &bad);
    assert!(r.error.is_none(), "a bad color is a warning, not an error");
    assert!(r.warnings.iter().any(|w| w.contains("color")));
    assert_eq!(r.clip.unwrap().settings.color, "#5b6cff");
}

#[test]
fn auto_tags_memes_and_valorant() {
    let t = open();
    let opts = |name: &str| ImportOptions { name: Some(name.into()), trim_silence: false, ..ImportOptions::default() };
    let boom = expect_clip(t.import_samples("a", &sine(260.0, 800, 48_000, 0.3), 48_000, &opts("Vine Boom")));
    let meme = boom.tags.get(&Facet::MemeType).cloned().unwrap_or_default();
    assert!(meme.contains(&"reaction".to_owned()), "{:?}", boom.tags);
    assert_eq!(boom.tags.get(&Facet::Category), Some(&vec!["memes".to_owned()]));

    let jett = expect_clip(t.import_samples("b", &sine(261.0, 800, 48_000, 0.3), 48_000, &opts("Jett ultimate voice line")));
    assert_eq!(jett.tags.get(&Facet::Agent), Some(&vec!["jett".to_owned()]));
    assert_eq!(jett.tags.get(&Facet::Role), Some(&vec!["duelist".to_owned()]));
    assert_eq!(jett.tags.get(&Facet::Category), Some(&vec!["valorant".to_owned()]));
    assert!(jett.tags[&Facet::LineType].contains(&"ultimate".to_owned()));

    let explicit = expect_clip(t.import_samples("c", &sine(262.0, 800, 48_000, 0.3), 48_000, &opts("what the fuck")));
    assert_eq!(explicit.content_rating, ContentRating::Explicit);

    let earrape = expect_clip(t.import_samples("d", &sine(263.0, 800, 48_000, 0.3), 48_000, &opts("bruh earrape")));
    assert_eq!(earrape.loudness_profile, LoudnessProfile::EarRape);

    // User tags win for single-valued facets.
    let mut o = opts("Vine Boom again");
    o.tags.insert(Facet::Category, vec!["sfx".into()]);
    let c = expect_clip(t.import_samples("e", &sine(264.0, 800, 48_000, 0.3), 48_000, &o));
    assert_eq!(c.tags.get(&Facet::Category), Some(&vec!["sfx".to_owned()]));
}

#[test]
fn a_finishing_patch_is_applied_before_the_single_write() {
    let t = open();
    let changes = std::sync::Arc::new(std::sync::Mutex::new(0usize));
    let counter = changes.clone();
    t.on_change(Box::new(move |_| *counter.lock().unwrap() += 1));
    let src = t.dir.path().join("line.wav");
    write_wav(&src, &sine(265.0, 800, 48_000, 0.3), 48_000, 1);
    // The auto-tagger would add sage (named in the line) next to the given jett.
    let mut opts =
        ImportOptions { name: Some("Sage, an invented line".into()), source_id: "valorant-wiki".into(), ..ImportOptions::default() };
    opts.tags.insert(Facet::Agent, vec!["jett".into()]);
    let mut fixed = std::collections::BTreeMap::new();
    fixed.insert(Facet::Agent, vec!["jett".to_owned()]);
    fixed.insert(Facet::Role, vec!["duelist".to_owned()]);
    fixed.insert(Facet::LineType, vec!["spike".to_owned()]);
    fixed.insert(Facet::MemeType, Vec::new());
    let finish = sounder_model::ClipPatch {
        tags: Some(fixed),
        transcript: Some(" Sage, an invented line. ".into()),
        misleading: Some(true),
        name: Some("ignored".into()),
        ..Default::default()
    };
    let clip = expect_clip(t.import_file_with_patch(&src, &opts, &finish));
    assert_eq!(clip.tags.get(&Facet::Agent), Some(&vec!["jett".to_owned()]), "{:?}", clip.tags);
    assert_eq!(clip.tags.get(&Facet::Role), Some(&vec!["duelist".to_owned()]));
    assert_eq!(clip.tags.get(&Facet::LineType), Some(&vec!["spike".to_owned()]));
    assert_eq!(clip.tags.get(&Facet::Category), Some(&vec!["valorant".to_owned()]), "unlisted facets keep the auto-tags");
    assert!(!clip.tags.contains_key(&Facet::MemeType));
    assert_eq!(clip.transcript.as_deref(), Some("Sage, an invented line."));
    assert!(clip.misleading);
    assert_eq!(clip.name, "Sage, an invented line", "only metadata fields are applied");
    assert_eq!(t.get_clip(&clip.id).unwrap().as_ref(), Some(&clip));
    assert_eq!(*changes.lock().unwrap(), 1, "one write");
}

#[test]
fn duplicate_audio_is_imported_with_a_warning() {
    let t = open();
    let samples = sine(410.0, 600, 48_000, 0.3);
    let first = expect_clip(t.import_samples("one", &samples, 48_000, &plain_opts("one")));
    let second = t.import_samples("two", &samples, 48_000, &plain_opts("two"));
    assert!(second.warnings.iter().any(|w| w.contains("identical audio") && w.contains("one")), "{:?}", second.warnings);
    let second = second.clip.unwrap();
    assert_ne!(first.id, second.id);
    assert_eq!(t.all_clips().unwrap().len(), 2);
}

#[test]
fn starter_pack_is_idempotent() {
    let t = open();
    let first = t.install_starter_pack().unwrap();
    let count = t.all_clips().unwrap().len();
    assert_eq!(first, count);
    assert_eq!(t.install_starter_pack().unwrap(), 0, "second install adds nothing");
    assert_eq!(t.all_clips().unwrap().len(), count);
}

/// An app update reopens the same data folder: the user's own clips stay, and starter sounds
/// they deleted are not reinstalled, even if the starter pack is installed again.
#[test]
fn deleted_starter_sounds_and_own_clips_survive_a_reopen() {
    let t = open();
    t.install_starter_pack().unwrap();
    let starters = t.all_clips().unwrap();
    assert!(starters.len() >= 2);
    let deleted: Vec<_> = starters.iter().take(2).map(|c| c.id.clone()).collect();
    t.delete_clips(&deleted).unwrap();
    let own = t.import_samples("my clip", &sine(330.0, 400, 48_000, 0.5), 48_000, &ImportOptions::default());
    let own = own.clip.unwrap_or_else(|| panic!("{:?}", own.error));
    let before: Vec<_> = t.all_clips().unwrap().into_iter().map(|c| c.id).collect();

    let TestLib { dir, lib } = t;
    drop(lib);
    let reopened = sounder_library::Library::open(dir.path()).unwrap();
    assert_eq!(reopened.install_starter_pack().unwrap(), 0, "deleted starter sounds stay deleted");
    let after: Vec<_> = reopened.all_clips().unwrap().into_iter().map(|c| c.id).collect();
    assert_eq!(after.len(), before.len());
    assert!(before.iter().all(|id| after.contains(id)));
    assert!(after.contains(&own.id));
    assert!(deleted.iter().all(|id| !after.contains(id)));
    assert!(reopened.clip_path(&own.id).unwrap().is_file(), "the clip's audio file is still there");
}

#[test]
fn stale_import_temp_files_are_removed_on_open() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("clips")).unwrap();
    std::fs::write(dir.path().join("clips").join(".import-c_dead.wav"), b"partial").unwrap();
    let _lib = sounder_library::Library::open(dir.path()).unwrap();
    assert!(!dir.path().join("clips").join(".import-c_dead.wav").exists());
}
