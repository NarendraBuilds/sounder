//! Offline analysis helpers used at import time and by the UI.
//!
//! These functions allocate and are meant for worker threads, never the audio thread. None of
//! them panics on bad input: NaN/Inf samples are treated as silence, zero sample rates and
//! empty buffers give neutral results.

use ebur128::{EbuR128, Mode};
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, Fft, FixedAsync, FixedSync, Resampler, SincInterpolationParameters, SincInterpolationType,
    WindowFunction,
};

use crate::util::{gain_to_db, ms_to_samples};

/// Largest boost [`normalization_gain_db`] will ever return, dB (keeps near-silent clips from
/// being pushed into the noise floor's face).
pub const MAX_NORMALIZATION_BOOST_DB: f32 = 24.0;
/// Largest cut [`normalization_gain_db`] will ever return, dB.
pub const MAX_NORMALIZATION_CUT_DB: f32 = 60.0;
/// Window length used by [`detect_silence`], ms.
pub const SILENCE_WINDOW_MS: f32 = 10.0;
/// Padding kept around the non-silent region by [`detect_silence`], ms.
pub const SILENCE_PADDING_MS: f32 = 10.0;

/// Loudness measurement of a clip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loudness {
    /// Integrated loudness (EBU R128). `None` for clips too short/quiet to gate (< 400 ms or silent).
    pub lufs: Option<f32>,
    /// True peak, dBTP (4× oversampled).
    pub peak_dbtp: f32,
}

/// Copy with NaN/Inf replaced by 0 (only allocates when needed).
fn finite(samples: &[f32]) -> std::borrow::Cow<'_, [f32]> {
    if samples.iter().all(|x| x.is_finite()) {
        std::borrow::Cow::Borrowed(samples)
    } else {
        std::borrow::Cow::Owned(samples.iter().map(|&x| if x.is_finite() { x } else { 0.0 }).collect())
    }
}

/// Measure integrated loudness (ITU-R BS.1770 / EBU R128, mono = one front channel) and true
/// peak of mono samples.
pub fn measure_loudness(samples: &[f32], sample_rate: u32) -> Loudness {
    let samples = finite(samples);
    let fallback = Loudness { lufs: None, peak_dbtp: peak_db(&samples) };
    if sample_rate == 0 || samples.is_empty() {
        return fallback;
    }
    let Ok(mut meter) = EbuR128::new(1, sample_rate, Mode::I | Mode::TRUE_PEAK) else {
        return fallback;
    };
    if meter.add_frames_f32(&samples).is_err() {
        return fallback;
    }
    let lufs = meter.loudness_global().ok().filter(|l| l.is_finite()).map(|l| l as f32);
    let peak_dbtp = meter
        .true_peak(0)
        .ok()
        .filter(|p| p.is_finite())
        .map(|p| gain_to_db(p as f32).max(fallback.peak_dbtp))
        .unwrap_or(fallback.peak_dbtp);
    Loudness { lufs, peak_dbtp }
}

/// Gain (dB) that brings a clip to `target_lufs` without pushing its true peak above `ceiling_dbtp`.
/// Falls back to peak normalization when `lufs` is `None` (attenuation only: a short or
/// near-silent clip is never boosted). The result is limited to
/// −[`MAX_NORMALIZATION_CUT_DB`]..=+[`MAX_NORMALIZATION_BOOST_DB`]; non-finite inputs give 0.
pub fn normalization_gain_db(loudness: &Loudness, target_lufs: f32, ceiling_dbtp: f32) -> f32 {
    let by_peak = ceiling_dbtp - loudness.peak_dbtp;
    let g = match loudness.lufs.filter(|l| l.is_finite()) {
        Some(l) => (target_lufs - l).min(by_peak),
        None => by_peak.min(0.0),
    };
    if g.is_nan() { 0.0 } else { g.clamp(-MAX_NORMALIZATION_CUT_DB, MAX_NORMALIZATION_BOOST_DB) }
}

/// Returns `(start, end)` sample indices (end exclusive) of the non-silent region, keeping ~10 ms of
/// padding. Returns `(0, len)` if everything is silent.
///
/// The signal is cut into 10 ms windows; a window is "sound" when its RMS reaches
/// `threshold_db` (dBFS). The region spans from the first to the last sound window.
pub fn detect_silence(samples: &[f32], sample_rate: u32, threshold_db: f32) -> (usize, usize) {
    let len = samples.len();
    if len == 0 || sample_rate == 0 {
        return (0, len);
    }
    let win = ms_to_samples(SILENCE_WINDOW_MS, sample_rate).max(1);
    let pad = ms_to_samples(SILENCE_PADDING_MS, sample_rate);
    let threshold = if threshold_db.is_nan() { -60.0 } else { threshold_db };
    let loud = |chunk: &[f32]| rms_db(chunk) >= threshold;
    let first = samples.chunks(win).position(loud);
    let last = samples.chunks(win).rposition(loud);
    match (first, last) {
        (Some(f), Some(l)) => {
            let start = (f * win).saturating_sub(pad);
            let end = ((l + 1) * win + pad).min(len);
            (start, end)
        }
        _ => (0, len),
    }
}

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// Reduced ratios up to this size use the (fast, exact-ratio) FFT resampler.
const MAX_FFT_RATIO_TERM: usize = 4096;
const CHUNK: usize = 1024;

/// Resample by the exact rational ratio `to / from` (any positive integers). Output length is
/// `ceil(len · to / from)`, with the resampler delay removed and the tail flushed.
pub(crate) fn resample_ratio(input: &[f32], from: usize, to: usize) -> Vec<f32> {
    if input.is_empty() || from == 0 || to == 0 {
        return input.to_vec();
    }
    let g = gcd(from, to);
    let (a, b) = (from / g, to / g);
    if a == b {
        return input.to_vec();
    }
    let input = finite(input);
    let expected = (input.len() as u64 * b as u64).div_ceil(a as u64) as usize;
    let run = |r: &mut dyn Resampler<f32>| -> Option<Vec<f32>> {
        let adapter = InterleavedSlice::new(&input[..], 1, input.len()).ok()?;
        let out = r.process_all(&adapter, input.len(), None).ok()?;
        Some(out.take_data())
    };
    let fft = (a.max(b) <= MAX_FFT_RATIO_TERM)
        .then(|| Fft::<f32>::new(a, b, CHUNK, 1, FixedSync::Input).ok())
        .flatten()
        .and_then(|mut r| run(&mut r));
    let out = fft.or_else(|| {
        let params = SincInterpolationParameters::new(256, WindowFunction::BlackmanHarris2)
            .interpolation(SincInterpolationType::Cubic);
        Async::<f32>::new_sinc(b as f64 / a as f64, 1.0, &params, CHUNK, 1, FixedAsync::Input)
            .ok()
            .and_then(|mut r| run(&mut r))
    });
    let mut out = out.unwrap_or_else(|| linear_resample(&input, a, b, expected));
    out.resize(expected, 0.0);
    out.iter_mut().for_each(|x| *x = crate::util::sanitize(*x));
    out
}

/// Last-resort linear interpolation (only used if rubato rejects the configuration).
fn linear_resample(input: &[f32], from: usize, to: usize, len: usize) -> Vec<f32> {
    let step = from as f64 / to as f64;
    (0..len)
        .map(|i| {
            let pos = i as f64 * step;
            let j = pos.floor() as usize;
            let f = (pos - j as f64) as f32;
            let x0 = input.get(j).copied().unwrap_or(0.0);
            let x1 = input.get(j + 1).copied().unwrap_or(0.0);
            x0 + (x1 - x0) * f
        })
        .collect()
}

/// High-quality sample-rate conversion (rubato sinc). Returns the input unchanged when rates match.
///
/// Uses rubato's FFT resampler for the exact rational ratio (the common case: 44.1/48/96 kHz,
/// …) and its band-limited sinc resampler (256 taps, Blackman-Harris) when the reduced ratio is
/// unwieldy. Output length is `ceil(len · to / from)`; the resampler delay is compensated and its
/// tail flushed. A zero rate returns the input unchanged.
pub fn resample(input: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
    if from_rate == to_rate || from_rate == 0 || to_rate == 0 {
        return input.to_vec();
    }
    resample_ratio(input, from_rate as usize, to_rate as usize)
}

/// Average interleaved channels to mono. A trailing partial frame is dropped; `channels` 0 or 1
/// returns the input unchanged.
pub fn downmix(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    let scale = 1.0 / channels as f32;
    interleaved.chunks_exact(channels).map(|f| f.iter().sum::<f32>() * scale).collect()
}

/// Sample peak, dBFS (−120 for silence; NaN samples ignored).
pub fn peak_db(buf: &[f32]) -> f32 {
    gain_to_db(buf.iter().fold(0f32, |m, x| if x.is_finite() { m.max(x.abs()) } else { m }))
}

/// RMS level, dBFS (−120 for silence or an empty buffer; NaN samples count as silence).
pub fn rms_db(buf: &[f32]) -> f32 {
    if buf.is_empty() {
        return -120.0;
    }
    let ms = buf.iter().map(|&x| if x.is_finite() { x as f64 * x as f64 } else { 0.0 }).sum::<f64>() / buf.len() as f64;
    gain_to_db(ms.sqrt() as f32)
}

/// Peak envelope with exactly `buckets` points (0..1 linear), for waveform display. Each point is
/// the absolute peak of its slice of the clip; with fewer samples than buckets, samples repeat.
pub fn waveform_peaks(samples: &[f32], buckets: usize) -> Vec<f32> {
    if buckets == 0 || samples.is_empty() {
        return Vec::new();
    }
    let len = samples.len();
    (0..buckets)
        .map(|i| {
            let s = (i as u64 * len as u64 / buckets as u64) as usize;
            let e = (((i + 1) as u64 * len as u64 / buckets as u64) as usize).max(s + 1).min(len);
            samples[s.min(len - 1)..e]
                .iter()
                .fold(0f32, |m, x| if x.is_finite() { m.max(x.abs()) } else { m })
                .min(1.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn sine(hz: f32, amp: f32, sr: u32, secs: f32) -> Vec<f32> {
        let n = (sr as f32 * secs) as usize;
        (0..n).map(|i| amp * (TAU * hz * i as f32 / sr as f32).sin()).collect()
    }

    fn zc_freq(x: &[f32], sr: u32) -> f32 {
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
        count as f32 * sr as f32 / (last - first.unwrap_or(0.0))
    }

    #[test]
    fn sine_1k_minus_20_dbfs_is_minus_23_lufs() {
        let x = sine(1000.0, 0.1, 48_000, 5.0);
        let l = measure_loudness(&x, 48_000);
        let lufs = l.lufs.expect("gated");
        assert!((lufs + 23.0).abs() < 0.5, "{lufs}");
        assert!((l.peak_dbtp + 20.0).abs() < 0.3, "{}", l.peak_dbtp);
        // Same at 44.1 kHz.
        let y = sine(1000.0, 0.1, 44_100, 5.0);
        assert!((measure_loudness(&y, 44_100).lufs.unwrap() + 23.0).abs() < 0.5);
    }

    #[test]
    fn short_or_silent_clips_have_no_lufs() {
        assert_eq!(measure_loudness(&vec![0.0; 48_000], 48_000).lufs, None);
        assert_eq!(measure_loudness(&sine(440.0, 0.5, 48_000, 0.2), 48_000).lufs, None);
        assert_eq!(measure_loudness(&[], 48_000).lufs, None);
        let l = measure_loudness(&[f32::NAN, 0.5, f32::INFINITY], 0);
        assert!(l.lufs.is_none() && (l.peak_dbtp + 6.02).abs() < 0.1);
    }

    #[test]
    fn true_peak_exceeds_sample_peak_for_intersample_peaks() {
        // fs/4 sine with 45° phase: samples at ±0.707·A, true peak A.
        let x: Vec<f32> = (0..48_000).map(|n| (TAU * 0.25 * n as f32 + TAU / 8.0).sin() * 0.9).collect();
        let l = measure_loudness(&x, 48_000);
        assert!(l.peak_dbtp > peak_db(&x) + 2.0, "{} vs {}", l.peak_dbtp, peak_db(&x));
    }

    #[test]
    fn normalization_gain() {
        let l = Loudness { lufs: Some(-23.0), peak_dbtp: -10.0 };
        assert!((normalization_gain_db(&l, -16.0, -1.0) - 7.0).abs() < 1e-6);
        let l = Loudness { lufs: Some(-23.0), peak_dbtp: -3.0 };
        assert!((normalization_gain_db(&l, -16.0, -1.0) - 2.0).abs() < 1e-6);
        let l = Loudness { lufs: None, peak_dbtp: 2.0 };
        assert!((normalization_gain_db(&l, -16.0, -1.0) + 3.0).abs() < 1e-6);
        let l = Loudness { lufs: None, peak_dbtp: -30.0 };
        assert_eq!(normalization_gain_db(&l, -16.0, -1.0), 0.0);
        let l = Loudness { lufs: Some(-80.0), peak_dbtp: -70.0 };
        assert_eq!(normalization_gain_db(&l, -16.0, -1.0), MAX_NORMALIZATION_BOOST_DB);
        let l = Loudness { lufs: Some(f32::NAN), peak_dbtp: -3.0 };
        assert_eq!(normalization_gain_db(&l, -16.0, -1.0), 0.0);
    }

    #[test]
    fn silence_detection_trims_with_padding() {
        let mut x = vec![0.0f32; 48_000];
        x.extend(sine(440.0, 0.5, 48_000, 1.0));
        x.extend(vec![0.0001f32; 24_000]);
        let (s, e) = detect_silence(&x, 48_000, -50.0);
        assert_eq!(s, 48_000 - 480);
        assert_eq!(e, 96_000 + 480);
        assert_eq!(detect_silence(&vec![0.0; 1000], 48_000, -50.0), (0, 1000));
        assert_eq!(detect_silence(&[], 48_000, -50.0), (0, 0));
        // Sound right at the edges: padding is clamped.
        let y = sine(440.0, 0.5, 48_000, 0.1);
        assert_eq!(detect_silence(&y, 48_000, -50.0), (0, y.len()));
    }

    #[test]
    fn resample_lengths_and_frequency() {
        for (from, to) in [(44_100u32, 48_000u32), (48_000, 44_100), (22_050, 48_000), (96_000, 48_000), (8_000, 48_000), (44_056, 48_000)] {
            let x = sine(1000.0, 0.5, from, 1.0);
            let y = resample(&x, from, to);
            let expect = (x.len() as u64 * to as u64).div_ceil(from as u64) as usize;
            assert_eq!(y.len(), expect, "{from}->{to}");
            let mid = &y[y.len() / 10..y.len() * 9 / 10];
            let f = zc_freq(mid, to);
            assert!((f - 1000.0).abs() < 1.0, "{from}->{to}: {f}");
            // Level preserved, delay compensated (the sine starts at 0 going up).
            let peak = mid.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!((peak - 0.5).abs() < 0.01, "{from}->{to}: {peak}");
            let quarter = (to / 4000) as usize; // first positive peak, 1/4 period
            assert!(y[quarter] > 0.4, "{from}->{to}: alignment {}", y[quarter]);
        }
        assert_eq!(resample(&[0.1, 0.2], 48_000, 48_000), vec![0.1, 0.2]);
        assert!(resample(&[], 44_100, 48_000).is_empty());
        assert_eq!(resample(&[0.5; 10], 0, 48_000).len(), 10);
        // Tiny input still works and stays finite.
        let tiny = resample(&[1.0, f32::NAN, -1.0], 44_100, 48_000);
        assert_eq!(tiny.len(), 4);
        assert!(tiny.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn downmix_and_peaks() {
        assert_eq!(downmix(&[1.0, 0.0, 0.5, 0.5, 9.0], 2), vec![0.5, 0.5]);
        assert_eq!(downmix(&[1.0, 2.0], 1), vec![1.0, 2.0]);
        assert!((peak_db(&[0.5, -1.0, f32::NAN]) - 0.0).abs() < 1e-6);
        assert_eq!(rms_db(&[]), -120.0);
        assert!((rms_db(&[0.5, -0.5]) + 6.0206).abs() < 1e-3);
        let p = waveform_peaks(&[0.1, -0.9, 0.3, 2.0, 0.0], 3);
        assert_eq!(p.len(), 3);
        assert_eq!(p, vec![0.1, 0.9, 1.0]);
        let q = waveform_peaks(&[0.2, -0.4], 5);
        assert_eq!(q.len(), 5);
        assert!(waveform_peaks(&[], 5).is_empty() && waveform_peaks(&[1.0], 0).is_empty());
        let w = waveform_peaks(&vec![0.25; 100_000], 800);
        assert_eq!(w.len(), 800);
    }
}
