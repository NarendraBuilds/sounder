//! Behaviour that depends on the real `sounder-dsp` analysis (LUFS, silence detection,
//! resampling, starter pack, preset chains). The stub crate returns placeholders, so these tests
//! are ignored until it is implemented.

mod common;

use common::*;
use sounder_model::{ImportOptions, LoudnessProfile, Settings};

#[test]
#[ignore = "needs sounder-dsp"]
fn loudness_is_measured_and_normalized_toward_the_target() {
    let t = open();
    let quiet = expect_clip(t.import_samples("quiet", &sine(440.0, 3000, 48_000, 0.02), 48_000, &plain_opts("quiet")));
    let lufs = quiet.lufs.expect("integrated loudness is measured");
    assert!(lufs < -30.0, "a -34 dBFS tone is quiet: {lufs}");
    assert!(quiet.norm_gain_db > 0.0, "quiet clips are boosted: {}", quiet.norm_gain_db);
    assert!(quiet.peak_dbtp.unwrap() + quiet.norm_gain_db <= -0.9, "the boost respects the limiter ceiling");

    let loud = expect_clip(t.import_samples("loud", &sine(441.0, 3000, 48_000, 0.95), 48_000, &plain_opts("loud")));
    assert!(loud.norm_gain_db < 0.0, "loud clips are attenuated: {}", loud.norm_gain_db);
    assert_eq!(loud.loudness_profile, LoudnessProfile::Loud, "above -9 LUFS is tagged loud");

    // A different target changes the gain.
    let mut s = Settings::default();
    s.library.target_lufs = -24.0;
    t.save_settings(&s).unwrap();
    let softer = expect_clip(t.import_samples("q2", &sine(442.0, 3000, 48_000, 0.02), 48_000, &plain_opts("q2")));
    assert!(softer.norm_gain_db < quiet.norm_gain_db);
}

#[test]
#[ignore = "needs sounder-dsp"]
fn leading_and_trailing_silence_is_trimmed() {
    let t = open();
    let mut samples = vec![0.0f32; 24_000];
    samples.extend(sine(440.0, 1000, 48_000, 0.5));
    samples.extend(vec![0.0f32; 48_000]);
    let opts = ImportOptions { name: Some("padded".into()), auto_tag: false, ..ImportOptions::default() };
    let r = t.import_samples("padded", &samples, 48_000, &opts);
    assert!(r.warnings.iter().any(|w| w.contains("trimmed")), "{:?}", r.warnings);
    let clip = expect_clip(r);
    assert!((450..=520).contains(&clip.settings.start_ms), "{}", clip.settings.start_ms);
    let end = clip.settings.end_ms.expect("trailing silence trimmed");
    assert!((1480..=1560).contains(&end), "{end}");
    assert_eq!(clip.source_duration_ms, 2500);
    assert!((950..=1100).contains(&clip.duration_ms), "{}", clip.duration_ms);
}

#[test]
#[ignore = "needs sounder-dsp"]
fn sources_are_resampled_to_the_engine_rate() {
    let t = open();
    let clip = expect_clip(t.import_samples("cd", &sine(440.0, 1000, 44_100, 0.4), 44_100, &plain_opts("cd")));
    let buf = t.playback_buffer(&clip.id).unwrap();
    assert!(buf.len().abs_diff(48_000) < 100, "{}", buf.len());
    let wav = t.render_wav(&clip.id, 24_000, None).unwrap();
    let reader = hound::WavReader::new(std::io::Cursor::new(&wav)).unwrap();
    assert!((reader.len() as i64 - 24_000).abs() < 100, "{}", reader.len());
}

#[test]
#[ignore = "needs sounder-dsp"]
fn starter_pack_installs_clips() {
    let t = open();
    let n = t.install_starter_pack().unwrap();
    assert!(n > 0);
    let clips = t.all_clips().unwrap();
    assert_eq!(clips.len(), n);
    assert!(clips.iter().all(|c| c.provenance.as_ref().is_some_and(|p| !p.source_id.is_empty())));
    assert_eq!(t.install_starter_pack().unwrap(), 0);
}

#[test]
#[ignore = "needs sounder-dsp"]
fn builtin_presets_have_effect_chains() {
    let t = open();
    let presets = t.presets().unwrap();
    assert!(presets.iter().filter(|p| p.builtin).all(|p| !p.chain.effects.is_empty()));
}
