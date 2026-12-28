//! Shared signal generators and measurements for the integration tests.
#![allow(dead_code)]

use std::f32::consts::TAU;

use sounder_dsp::effects::biquad::Biquad;
use sounder_dsp::util::Rng;
use sounder_model::FilterKind;

/// Engine sample rate.
pub const SR: u32 = 48_000;
/// Engine block size.
pub const BLOCK: usize = 480;

/// Speech-like signal: a glottal pulse train with a wandering pitch through three vowel formant
/// resonators, gated into syllables, peak-normalized to `amp`.
pub fn speechlike(n: usize, amp: f32) -> Vec<f32> {
    let sr = SR as f32;
    let mut f1 = Biquad::design(FilterKind::BandPass, SR, 700.0, 4.0, 0.0);
    let mut f2 = Biquad::design(FilterKind::BandPass, SR, 1200.0, 5.0, 0.0);
    let mut f3 = Biquad::design(FilterKind::BandPass, SR, 2600.0, 6.0, 0.0);
    let mut phase = 0.0f32;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / sr;
        let f0 = 130.0 + 25.0 * (TAU * 0.7 * t).sin() + 10.0 * (TAU * 3.1 * t).sin();
        phase += f0 / sr;
        let pulse = if phase >= 1.0 {
            phase -= 1.0;
            1.0
        } else {
            0.0
        };
        let v = 4.0 * f1.tick(pulse) + 3.0 * f2.tick(pulse) + 1.5 * f3.tick(pulse);
        let syl = (0.5 - 0.5 * (TAU * 3.5 * t).cos()).powf(0.7);
        out.push(v * syl);
    }
    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-9);
    out.iter_mut().for_each(|v| *v *= amp / peak);
    out
}

/// Uniform white noise in `[-amp, amp]`.
pub fn noise(n: usize, amp: f32, seed: u64) -> Vec<f32> {
    let mut rng = Rng::new(seed);
    (0..n).map(|_| amp * rng.bipolar()).collect()
}

/// Unit impulses every 250 ms, scaled by `amp`.
pub fn impulses(n: usize, amp: f32) -> Vec<f32> {
    (0..n).map(|i| if i % 12_000 == 0 { amp } else { 0.0 }).collect()
}

/// Peak absolute value.
pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

/// RMS level, dBFS.
pub fn rms_db(x: &[f32]) -> f32 {
    sounder_dsp::analysis::rms_db(x)
}

/// Feed `input` through `f` in engine-sized blocks.
pub fn run_blocks(input: &[f32], mut f: impl FnMut(&mut [f32])) -> Vec<f32> {
    let mut out = input.to_vec();
    for chunk in out.chunks_mut(BLOCK) {
        f(chunk);
    }
    out
}
