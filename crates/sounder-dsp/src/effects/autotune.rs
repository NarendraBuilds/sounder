//! `AutoTune`: YIN pitch detection on a decimated copy of the voice, snapping to the nearest
//! note of a key/scale, glide by `speed`, and resynthesis through the [`StftShifter`].

use sounder_model::{FilterKind, Scale};

use super::biquad::{Biquad, cascade_tick};
use super::stft::{StftShifter, realtime_fft_size};
use crate::Processor;
use crate::util::{DelayLine, db_to_gain, sanitize};

/// Lowest detected fundamental, Hz.
pub const MIN_F0_HZ: f32 = 70.0;
/// Highest detected fundamental, Hz.
pub const MAX_F0_HZ: f32 = 1000.0;
/// YIN aperiodicity threshold.
const YIN_THRESHOLD: f32 = 0.15;
/// Below this RMS (dBFS) the input is treated as unvoiced.
const VOICED_FLOOR_DB: f32 = -50.0;

/// Pitch classes (relative to the key) allowed by `scale`.
pub fn scale_mask(scale: Scale) -> [bool; 12] {
    let steps: &[usize] = match scale {
        Scale::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
        Scale::Major => &[0, 2, 4, 5, 7, 9, 11],
        Scale::Minor => &[0, 2, 3, 5, 7, 8, 10],
        Scale::PentatonicMajor => &[0, 2, 4, 7, 9],
        Scale::PentatonicMinor => &[0, 3, 5, 7, 10],
    };
    let mut mask = [false; 12];
    for &s in steps {
        mask[s] = true;
    }
    mask
}

/// Nearest allowed MIDI note (fractional input) for `key` (0 = C) and a scale mask.
pub fn snap_to_scale(midi: f32, key: u8, mask: &[bool; 12]) -> f32 {
    let center = midi.round() as i32;
    let mut best = midi.round();
    let mut best_dist = f32::MAX;
    for m in center - 6..=center + 6 {
        let pc = (m - key as i32).rem_euclid(12) as usize;
        if mask[pc] {
            let d = (m as f32 - midi).abs();
            if d < best_dist {
                best_dist = d;
                best = m as f32;
            }
        }
    }
    best
}

/// YIN fundamental-frequency estimator running on a decimated (≈ 12 kHz) signal.
pub struct PitchDetector {
    decim: usize,
    phase: usize,
    rate: f32,
    aa: [Biquad; 2],
    ring: Vec<f32>,
    pos: usize,
    window: usize,
    min_lag: usize,
    max_lag: usize,
    frame: Vec<f32>,
    diff: Vec<f32>,
    voiced_floor: f32,
}

impl PitchDetector {
    /// Allocate a detector for `sample_rate`.
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(1);
        let decim = ((sr as f32 / 12_000.0).round() as usize).max(1);
        let rate = sr as f32 / decim as f32;
        let min_lag = ((rate / MAX_F0_HZ).floor() as usize).max(2);
        let max_lag = ((rate / MIN_F0_HZ).ceil() as usize).max(min_lag + 2);
        let window = max_lag + max_lag / 2;
        let lp = super::clamp_hz(2000.0f32.min(0.4 * rate), sr);
        Self {
            decim,
            phase: 0,
            rate,
            aa: [
                Biquad::design(FilterKind::LowPass, sr, lp, 0.707, 0.0),
                Biquad::design(FilterKind::LowPass, sr, lp, 0.707, 0.0),
            ],
            ring: vec![0.0; window + max_lag + 2],
            pos: 0,
            window,
            min_lag,
            max_lag,
            frame: vec![0.0; window + max_lag + 2],
            diff: vec![0.0; max_lag + 2],
            voiced_floor: db_to_gain(VOICED_FLOOR_DB),
        }
    }

    /// Feed one full-rate sample.
    #[inline]
    pub fn push(&mut self, x: f32) {
        let v = cascade_tick(&mut self.aa, x);
        self.phase += 1;
        if self.phase >= self.decim {
            self.phase = 0;
            self.ring[self.pos] = v;
            self.pos += 1;
            if self.pos == self.ring.len() {
                self.pos = 0;
            }
        }
    }

    /// Estimate the fundamental of the most recent window; `None` when unvoiced or silent.
    pub fn detect(&mut self) -> Option<f32> {
        let len = self.ring.len();
        // Linearize, oldest first.
        let (a, b) = self.ring.split_at(self.pos);
        self.frame[..b.len()].copy_from_slice(b);
        self.frame[b.len()..len].copy_from_slice(a);
        let w = self.window;
        let x = &self.frame[len - w - self.max_lag..len];
        let energy: f32 = x[self.max_lag..].iter().map(|v| v * v).sum();
        if !energy.is_finite() || (energy / w as f32).sqrt() < self.voiced_floor {
            return None;
        }
        // Difference function d(τ) and cumulative-mean normalization.
        self.diff[0] = 1.0;
        let mut running = 0.0f32;
        for tau in 1..=self.max_lag {
            let mut d = 0.0f32;
            for j in 0..w {
                let e = x[j] - x[j + tau];
                d += e * e;
            }
            running += d;
            self.diff[tau] = if running > 0.0 { d * tau as f32 / running } else { 1.0 };
        }
        let mut tau = self.min_lag;
        let mut found = None;
        while tau < self.max_lag {
            if self.diff[tau] < YIN_THRESHOLD {
                while tau + 1 < self.max_lag && self.diff[tau + 1] < self.diff[tau] {
                    tau += 1;
                }
                found = Some(tau);
                break;
            }
            tau += 1;
        }
        let tau = found?;
        let (a, b, c) = (self.diff[tau - 1], self.diff[tau], self.diff[tau + 1]);
        let den = a - 2.0 * b + c;
        let delta = if den.abs() > 1e-9 { (0.5 * (a - c) / den).clamp(-1.0, 1.0) } else { 0.0 };
        let f0 = self.rate / (tau as f32 + delta);
        (f0.is_finite() && (MIN_F0_HZ * 0.9..=MAX_F0_HZ * 1.1).contains(&f0)).then_some(f0)
    }

    /// Clear the history.
    pub fn reset(&mut self) {
        self.aa.iter_mut().for_each(Biquad::reset);
        self.ring.fill(0.0);
        self.pos = 0;
        self.phase = 0;
    }
}

/// Scale-snapped pitch correction. Latency: the shifter's (`fft_size − 1`); the dry path is
/// delayed to match.
pub struct AutoTune {
    shifter: StftShifter,
    detector: PitchDetector,
    key: u8,
    mask: [bool; 12],
    glide: f32,
    correction: f32,
    counter: usize,
    hop: usize,
    dry: DelayLine,
    latency: usize,
    mix: f32,
}

impl AutoTune {
    /// `key` 0 = C … 11 = B; `speed` 0 = slow/natural glide (~300 ms), 1 = hard snap.
    pub fn new(sample_rate: u32, key: u8, scale: Scale, speed: f32, mix: f32) -> Self {
        let shifter = StftShifter::new(realtime_fft_size(sample_rate), sample_rate);
        let hop = shifter.hop();
        let latency = shifter.latency();
        let speed = speed.clamp(0.0, 1.0);
        let tc_ms = 1.0 + 300.0 * (1.0 - speed) * (1.0 - speed);
        let hop_ms = hop as f32 * 1000.0 / sample_rate.max(1) as f32;
        Self {
            shifter,
            detector: PitchDetector::new(sample_rate),
            key: key.min(11),
            mask: scale_mask(scale),
            glide: (-hop_ms / tc_ms).exp(),
            correction: 0.0,
            counter: 0,
            hop,
            dry: DelayLine::new(latency),
            latency,
            mix: mix.clamp(0.0, 1.0),
        }
    }

    /// Current pitch correction, semitones.
    pub fn correction_semitones(&self) -> f32 {
        self.correction
    }

    fn update(&mut self) {
        let want = match self.detector.detect() {
            Some(f0) => {
                let midi = 69.0 + 12.0 * (f0 / 440.0).log2();
                snap_to_scale(midi, self.key, &self.mask) - midi
            }
            None => 0.0,
        };
        self.correction = want + self.glide * (self.correction - want);
        self.shifter.set_ratio(2f32.powf(self.correction / 12.0));
    }
}

impl Processor for AutoTune {
    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let d = sanitize(*x);
            self.detector.push(d);
            self.counter += 1;
            if self.counter >= self.hop {
                self.counter = 0;
                self.update();
            }
            let wet = self.shifter.tick(d);
            self.dry.push(d);
            let dry = self.dry.read(self.latency);
            *x = sanitize(super::blend(dry, wet, self.mix));
        }
    }

    fn reset(&mut self) {
        self.shifter.reset();
        self.shifter.set_ratio(1.0);
        self.detector.reset();
        self.correction = 0.0;
        self.counter = 0;
        self.dry.clear();
    }

    fn latency_samples(&self) -> usize {
        self.latency
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn snapping() {
        let major = scale_mask(Scale::Major);
        // C major: 61 (C#) is not allowed → nearest is 60 or 62; 61.2 → 62.
        assert_eq!(snap_to_scale(61.2, 0, &major), 62.0);
        assert_eq!(snap_to_scale(60.4, 0, &major), 60.0);
        // D major (key 2): F#(66) allowed, F(65) not.
        assert_eq!(snap_to_scale(65.3, 2, &major), 66.0);
        let chroma = scale_mask(Scale::Chromatic);
        assert_eq!(snap_to_scale(69.49, 9, &chroma), 69.0);
    }

    #[test]
    fn yin_detects_sine_and_harmonic_tone() {
        for f in [110.0f32, 220.0, 440.0] {
            let mut d = PitchDetector::new(48_000);
            for n in 0..9600 {
                let t = n as f32 / 48_000.0;
                d.push(0.3 * (TAU * f * t).sin() + 0.2 * (TAU * 2.0 * f * t).sin() + 0.1 * (TAU * 3.0 * f * t).sin());
            }
            let got = d.detect().expect("voiced");
            assert!((got - f).abs() / f < 0.01, "{f}: {got}");
        }
        let mut d = PitchDetector::new(48_000);
        for _ in 0..9600 {
            d.push(0.0);
        }
        assert_eq!(d.detect(), None);
    }

    #[test]
    fn hard_tune_pulls_sharp_note_onto_scale() {
        // 226 Hz is ~0.47 st sharp of A3 (220 Hz, in C major).
        let mut at = AutoTune::new(48_000, 0, Scale::Major, 1.0, 1.0);
        let mut b: Vec<f32> = (0..48_000 * 2).map(|n| 0.4 * (TAU * 226.0 * n as f32 / 48_000.0).sin()).collect();
        at.process(&mut b);
        assert!((at.correction_semitones() + 0.47).abs() < 0.05, "{}", at.correction_semitones());
        let tail = &b[48_000..];
        let mut crossings = Vec::new();
        for i in 1..tail.len() {
            if tail[i - 1] < 0.0 && tail[i] >= 0.0 {
                crossings.push(i as f32 - 1.0 + tail[i - 1] / (tail[i - 1] - tail[i]));
            }
        }
        let f = (crossings.len() - 1) as f32 * 48_000.0 / (crossings[crossings.len() - 1] - crossings[0]);
        assert!((f - 220.0).abs() < 2.0, "{f}");
    }
}
