//! Offline rendering of a clip with its non-destructive settings (PRD FR-3.4).
//! Order: trim → speed (varispeed, changes pitch) → pitch shift (duration-preserving) →
//! gain (normalization + user volume) → fades.
//!
//! * Speed is quantized to 0.001 and applied as an exact rational resampling ratio
//!   (rubato FFT resampler), so the rendered length is exactly [`rendered_len`] samples and
//!   [`rendered_duration_ms`] agrees with it to the millisecond.
//! * Pitch uses the offline (2048-point) STFT phase vocoder with its latency compensated, so it
//!   never changes the length.
//! * Fades are raised-cosine ramps on the rendered (post-speed) timeline; overlapping fades
//!   multiply.
//!
//! Allocates; run on a worker thread.

use sounder_model::ClipSettings;

use crate::effects::stft::shift_buffer;
use crate::util::{db_to_gain, ms_to_samples, sanitize};

/// Accepted speed range (values outside are clamped; NaN = 1).
pub const SPEED_RANGE: (f32, f32) = (0.25, 4.0);
/// Accepted pitch range, semitones (values outside are clamped; NaN = 0).
pub const PITCH_RANGE_ST: (f32, f32) = (-24.0, 24.0);
/// Accepted total gain (normalization + volume) range, dB.
pub const GAIN_RANGE_DB: (f32, f32) = (-60.0, 30.0);

/// Speed in thousandths (the resampling ratio is `per_mille : 1000`).
fn speed_per_mille(speed: f32) -> usize {
    let s = if speed.is_finite() { speed.clamp(SPEED_RANGE.0, SPEED_RANGE.1) } else { 1.0 };
    (s * 1000.0).round() as usize
}

/// `[start, end)` of the trimmed region in source samples.
fn trim_range(source_len: usize, sample_rate: u32, settings: &ClipSettings) -> (usize, usize) {
    let ms = |ms: u32| (ms as u64 * sample_rate as u64 / 1000) as usize;
    let start = ms(settings.start_ms).min(source_len);
    let end = settings.end_ms.map(ms).unwrap_or(source_len).clamp(start, source_len);
    (start, end)
}

/// Exact length in samples that [`render_clip`] produces.
pub fn rendered_len(source_len: usize, sample_rate: u32, settings: &ClipSettings) -> usize {
    let (start, end) = trim_range(source_len, sample_rate, settings);
    let q = speed_per_mille(settings.speed);
    ((end - start) as u64 * 1000).div_ceil(q as u64) as usize
}

/// Render `source` (mono, `sample_rate`) for playback. Output is mono at the same rate, exactly
/// [`rendered_len`] samples long.
pub fn render_clip(source: &[f32], sample_rate: u32, settings: &ClipSettings, norm_gain_db: f32) -> Vec<f32> {
    let sr = sample_rate.max(1);
    let (start, end) = trim_range(source.len(), sr, settings);
    let trimmed = &source[start..end];
    let q = speed_per_mille(settings.speed);
    let mut out = if q == 1000 { trimmed.to_vec() } else { crate::analysis::resample_ratio(trimmed, q, 1000) };

    let st = if settings.pitch_st.is_finite() { settings.pitch_st.clamp(PITCH_RANGE_ST.0, PITCH_RANGE_ST.1) } else { 0.0 };
    if st.abs() >= 0.01 && !out.is_empty() {
        out = shift_buffer(&out, sr, 2f32.powf(st / 12.0), None);
    }

    let db = norm_gain_db + settings.volume_db;
    let db = if db.is_finite() { db.clamp(GAIN_RANGE_DB.0, GAIN_RANGE_DB.1) } else { 0.0 };
    let gain = db_to_gain(db);
    for x in out.iter_mut() {
        *x = sanitize(*x * gain);
    }
    apply_fades(&mut out, sr, settings.fade_in_ms, settings.fade_out_ms);
    out
}

/// Raised-cosine fade gain for position `i` of an `n`-sample ramp (0 at `i = 0`).
#[inline]
fn ramp(i: usize, n: usize) -> f32 {
    0.5 - 0.5 * (std::f32::consts::PI * i as f32 / n as f32).cos()
}

fn apply_fades(out: &mut [f32], sample_rate: u32, fade_in_ms: u32, fade_out_ms: u32) {
    let len = out.len();
    let fin = ms_to_samples(fade_in_ms as f32, sample_rate).min(len);
    let fout = ms_to_samples(fade_out_ms as f32, sample_rate).min(len);
    for (i, x) in out.iter_mut().take(fin).enumerate() {
        *x *= ramp(i, fin);
    }
    for (j, x) in out.iter_mut().rev().take(fout).enumerate() {
        *x *= ramp(j, fout);
    }
}

/// Duration in ms after trim and speed, without rendering (the rendered length, rounded to ms).
pub fn rendered_duration_ms(source_len: usize, sample_rate: u32, settings: &ClipSettings) -> u32 {
    let sr = sample_rate.max(1) as u64;
    let n = rendered_len(source_len, sample_rate.max(1), settings) as u64;
    ((n * 1000 + sr / 2) / sr).min(u32::MAX as u64) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn sine(hz: f32, secs: f32) -> Vec<f32> {
        (0..(48_000.0 * secs) as usize).map(|n| 0.5 * (TAU * hz * n as f32 / 48_000.0).sin()).collect()
    }

    fn zc_freq(x: &[f32]) -> f32 {
        let mut first = None;
        let mut last = 0.0;
        let mut count = 0;
        for i in 1..x.len() {
            if x[i - 1] < 0.0 && x[i] >= 0.0 {
                let t = (i - 1) as f32 + x[i - 1] / (x[i - 1] - x[i]);
                if first.is_none() {
                    first = Some(t);
                } else {
                    count += 1;
                }
                last = t;
            }
        }
        count as f32 * 48_000.0 / (last - first.unwrap_or(0.0))
    }

    fn settings() -> ClipSettings {
        ClipSettings { fade_in_ms: 0, fade_out_ms: 0, ..Default::default() }
    }

    #[test]
    fn default_settings_are_identity_apart_from_gain() {
        let x = sine(440.0, 1.0);
        let y = render_clip(&x, 48_000, &settings(), -6.0206);
        assert_eq!(y.len(), x.len());
        for (a, b) in x.iter().zip(&y) {
            assert!((a * 0.5 - b).abs() < 1e-5);
        }
        assert_eq!(rendered_duration_ms(x.len(), 48_000, &settings()), 1000);
    }

    #[test]
    fn trim_selects_the_region() {
        let x: Vec<f32> = (0..48_000).map(|i| i as f32 / 48_000.0).collect();
        let s = ClipSettings { start_ms: 250, end_ms: Some(500), ..settings() };
        let y = render_clip(&x, 48_000, &s, 0.0);
        assert_eq!(y.len(), 12_000);
        assert!((y[0] - 0.25).abs() < 1e-6);
        assert_eq!(rendered_duration_ms(x.len(), 48_000, &s), 250);
        // Out-of-range trims are clamped, never panic.
        let s = ClipSettings { start_ms: 5_000, end_ms: Some(100), ..settings() };
        assert!(render_clip(&x, 48_000, &s, 0.0).is_empty());
        assert_eq!(rendered_duration_ms(x.len(), 48_000, &s), 0);
    }

    #[test]
    fn speed_changes_duration_and_pitch() {
        let x = sine(440.0, 2.0);
        for speed in [0.5f32, 0.8, 1.25, 2.0, 1.337] {
            let s = ClipSettings { speed, ..settings() };
            let y = render_clip(&x, 48_000, &s, 0.0);
            assert_eq!(y.len(), rendered_len(x.len(), 48_000, &s));
            let ms = rendered_duration_ms(x.len(), 48_000, &s);
            assert!((ms as f32 - 2000.0 / speed).abs() <= 10.0, "{speed}: {ms}");
            assert!((y.len() as f32 / 48.0 - ms as f32).abs() <= 1.0);
            let f = zc_freq(&y[4800..y.len() - 4800]);
            assert!((f - 440.0 * speed).abs() / (440.0 * speed) < 0.005, "{speed}: {f}");
        }
    }

    #[test]
    fn pitch_preserves_duration() {
        let x = sine(220.0, 2.0);
        let s = ClipSettings { pitch_st: 12.0, ..settings() };
        let y = render_clip(&x, 48_000, &s, 0.0);
        assert_eq!(y.len(), x.len());
        let f = zc_freq(&y[9600..y.len() - 9600]);
        assert!((f - 440.0).abs() < 440.0 * 0.03, "{f}");
        // Latency compensated: the tone starts at the start.
        let early = y[..2400].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(early > 0.2, "{early}");
        // Speed + pitch combine: 2× speed down an octave keeps 220 Hz in half the time.
        let s = ClipSettings { speed: 2.0, pitch_st: -12.0, ..settings() };
        let y = render_clip(&x, 48_000, &s, 0.0);
        assert_eq!(y.len(), 48_000);
        let f = zc_freq(&y[9600..y.len() - 9600]);
        assert!((f - 220.0).abs() < 220.0 * 0.03, "{f}");
    }

    #[test]
    fn fades_ramp_from_and_to_silence() {
        let x = vec![0.5f32; 48_000];
        let s = ClipSettings { fade_in_ms: 100, fade_out_ms: 200, ..settings() };
        let y = render_clip(&x, 48_000, &s, 0.0);
        assert_eq!(y[0], 0.0);
        assert!((y[2400] - 0.25).abs() < 1e-3, "mid fade-in {}", y[2400]);
        assert!((y[4800] - 0.5).abs() < 1e-6);
        assert!((y[30_000] - 0.5).abs() < 1e-6);
        assert!(y[47_999].abs() < 1e-3);
        assert!((y[48_000 - 4800] - 0.25).abs() < 1e-3);
        for w in y.windows(2) {
            assert!((w[1] - w[0]).abs() < 1e-3);
        }
        // Fades longer than the clip are clamped.
        let s = ClipSettings { fade_in_ms: 10_000, fade_out_ms: 10_000, ..settings() };
        let y = render_clip(&vec![0.5; 480], 48_000, &s, 0.0);
        assert!(y.iter().all(|v| v.is_finite() && v.abs() <= 0.5));
    }

    #[test]
    fn hostile_settings_do_not_panic() {
        let x = vec![0.1f32; 4800];
        let s = ClipSettings { speed: f32::NAN, pitch_st: f32::INFINITY, volume_db: f32::NAN, ..settings() };
        let y = render_clip(&x, 48_000, &s, f32::NAN);
        assert_eq!(y.len(), 4800);
        assert!(y.iter().all(|v| v.is_finite()));
        let s = ClipSettings { speed: 1000.0, pitch_st: -99.0, volume_db: 99.0, ..settings() };
        let y = render_clip(&x, 0, &s, 0.0);
        assert!(y.iter().all(|v| v.is_finite()));
        assert!(render_clip(&[], 48_000, &s, 0.0).is_empty());
    }

    #[test]
    fn ten_second_clip_renders_fast() {
        let x = sine(330.0, 10.0);
        let s = ClipSettings { speed: 1.25, pitch_st: -3.0, fade_in_ms: 20, fade_out_ms: 50, ..Default::default() };
        // Best of three, to be robust against a loaded test machine.
        let mut best = std::time::Duration::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let y = render_clip(&x, 48_000, &s, -3.0);
            best = best.min(t.elapsed());
            assert_eq!(y.len(), 384_000);
        }
        eprintln!("10 s render: {best:?}");
        assert!(best.as_millis() < 300, "{best:?}");
    }
}
