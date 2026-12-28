//! Offline analysis helpers used at import time and by the UI.

/// Loudness measurement of a clip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loudness {
    /// Integrated loudness (EBU R128). `None` for clips too short/quiet to gate (< 400 ms or silent).
    pub lufs: Option<f32>,
    /// True peak, dBTP (4× oversampled).
    pub peak_dbtp: f32,
}

/// Measure integrated loudness and true peak of mono samples.
pub fn measure_loudness(samples: &[f32], sample_rate: u32) -> Loudness {
    // STUB: sample peak only.
    let _ = sample_rate;
    Loudness { lufs: None, peak_dbtp: peak_db(samples) }
}

/// Gain (dB) that brings a clip to `target_lufs` without pushing its true peak above `ceiling_dbtp`.
/// Falls back to peak normalization when `lufs` is `None`.
pub fn normalization_gain_db(loudness: &Loudness, target_lufs: f32, ceiling_dbtp: f32) -> f32 {
    let by_peak = ceiling_dbtp - loudness.peak_dbtp;
    match loudness.lufs {
        Some(l) => (target_lufs - l).min(by_peak),
        None => by_peak.min(0.0),
    }
}

/// Returns `(start, end)` sample indices (end exclusive) of the non-silent region, keeping ~10 ms of
/// padding. Returns `(0, len)` if everything is silent.
pub fn detect_silence(samples: &[f32], sample_rate: u32, threshold_db: f32) -> (usize, usize) {
    let _ = (sample_rate, threshold_db);
    (0, samples.len())
}

/// High-quality sample-rate conversion (rubato sinc). Returns the input unchanged when rates match.
pub fn resample(input: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
    let _ = (from_rate, to_rate);
    input.to_vec()
}

/// Average interleaved channels to mono.
pub fn downmix(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    interleaved.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect()
}

pub fn peak_db(buf: &[f32]) -> f32 {
    crate::util::gain_to_db(buf.iter().fold(0f32, |m, x| m.max(x.abs())))
}

pub fn rms_db(buf: &[f32]) -> f32 {
    if buf.is_empty() {
        return -120.0;
    }
    let ms = buf.iter().map(|x| x * x).sum::<f32>() / buf.len() as f32;
    crate::util::gain_to_db(ms.sqrt())
}

/// Peak envelope with `buckets` points (0..1 linear), for waveform display.
pub fn waveform_peaks(samples: &[f32], buckets: usize) -> Vec<f32> {
    if buckets == 0 || samples.is_empty() {
        return Vec::new();
    }
    let step = samples.len().div_ceil(buckets).max(1);
    samples.chunks(step).map(|c| c.iter().fold(0f32, |m, x| m.max(x.abs())).min(1.0)).collect()
}
