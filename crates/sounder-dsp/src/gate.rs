//! Mic gate (PRD FR-3.6). Soundboard audio is never gated — only the voice bus.
//!
//! * [`GateMode::SounderPtt`]: open while the push-to-talk key is held, and for `release_ms`
//!   after it is released.
//! * [`GateMode::AlwaysOpen`]: never gates.
//! * [`GateMode::VoiceActivity`]: opens when the short-term RMS level (fast 2 ms attack, 20 ms
//!   release on the mean square) reaches the threshold; stays open while the level stays within
//!   3 dB below the threshold, then for `release_ms` more.
//!
//! Gain changes are linear ~5 ms ramps, so opening and closing never click. The gate adds no
//! latency.

use sounder_model::GateMode;

use crate::util::{db_to_gain, ms_to_samples, one_pole_coef, sanitize};

/// Ramp time for opening/closing, milliseconds.
pub const RAMP_MS: f32 = 5.0;
/// Hysteresis below the threshold that keeps an open voice-activity gate open, dB.
pub const HYSTERESIS_DB: f32 = 3.0;
/// Longest accepted release/hold, milliseconds.
pub const MAX_RELEASE_MS: u32 = 10_000;

/// Gate on the processed voice bus.
pub struct MicGate {
    mode: GateMode,
    ptt_held: bool,
    open: bool,
    sample_rate: u32,
    threshold_db: f32,
    release_ms: u32,
    /// Mean-square open threshold and keep-open threshold (linear power).
    open_power: f32,
    keep_power: f32,
    hold_samples: usize,
    hold: usize,
    power: f32,
    attack: f32,
    release: f32,
    gain: f32,
    step: f32,
}

impl MicGate {
    /// Gate in [`GateMode::SounderPtt`] mode, −45 dBFS voice threshold, 150 ms release; closed.
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(1);
        let mut gate = Self {
            mode: GateMode::SounderPtt,
            ptt_held: false,
            open: false,
            sample_rate: sr,
            threshold_db: -45.0,
            release_ms: 150,
            open_power: 0.0,
            keep_power: 0.0,
            hold_samples: 0,
            hold: 0,
            power: 0.0,
            attack: one_pole_coef(2.0, sr),
            release: one_pole_coef(20.0, sr),
            gain: 0.0,
            step: 1.0 / (RAMP_MS * 0.001 * sr as f32).max(1.0),
        };
        gate.set_vad_threshold_db(-45.0);
        gate.set_release_ms(150);
        gate
    }

    /// Switch mode; the gain ramps to the new state.
    pub fn set_mode(&mut self, mode: GateMode) {
        self.mode = mode;
    }

    /// Current mode.
    pub fn mode(&self) -> GateMode {
        self.mode
    }

    /// Push-to-talk key state (used in [`GateMode::SounderPtt`]).
    pub fn set_ptt(&mut self, held: bool) {
        self.ptt_held = held;
    }

    /// Voice-activity threshold, dBFS RMS (clamped to −90..=0; NaN keeps the current value).
    pub fn set_vad_threshold_db(&mut self, db: f32) {
        if db.is_nan() {
            return;
        }
        self.threshold_db = db.clamp(-90.0, 0.0);
        let g = db_to_gain(self.threshold_db);
        self.open_power = g * g;
        let k = db_to_gain(self.threshold_db - HYSTERESIS_DB);
        self.keep_power = k * k;
    }

    /// Hang time after PTT release / end of voice, ms (clamped to [`MAX_RELEASE_MS`]).
    pub fn set_release_ms(&mut self, ms: u32) {
        self.release_ms = ms.min(MAX_RELEASE_MS);
        self.hold_samples = ms_to_samples(self.release_ms as f32, self.sample_rate);
    }

    /// Apply the gate in place with short (~5 ms) gain ramps to avoid clicks.
    pub fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let v = sanitize(*x);
            self.open = match self.mode {
                GateMode::AlwaysOpen => true,
                GateMode::SounderPtt => self.ptt_step(),
                GateMode::VoiceActivity => self.vad_step(v),
            };
            let target = if self.open { 1.0 } else { 0.0 };
            if self.gain < target {
                self.gain = (self.gain + self.step).min(1.0);
            } else if self.gain > target {
                self.gain = (self.gain - self.step).max(0.0);
            }
            *x = v * self.gain;
        }
    }

    #[inline]
    fn ptt_step(&mut self) -> bool {
        if self.ptt_held {
            self.hold = self.hold_samples;
            true
        } else if self.open && self.hold > 0 {
            self.hold -= 1;
            true
        } else {
            false
        }
    }

    #[inline]
    fn vad_step(&mut self, v: f32) -> bool {
        let p = v * v;
        let coef = if p > self.power { self.attack } else { self.release };
        self.power = p + coef * (self.power - p);
        if self.power < 1e-20 {
            self.power = 0.0;
        }
        if self.power >= self.open_power || (self.open && self.power >= self.keep_power) {
            self.hold = self.hold_samples;
            true
        } else if self.open && self.hold > 0 {
            self.hold -= 1;
            true
        } else {
            false
        }
    }

    /// Logical gate state after the last processed sample (the audible gain may still be
    /// ramping).
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Current gate gain, 0..=1.
    pub fn gain(&self) -> f32 {
        self.gain
    }

    /// Close the gate and clear level/hold state.
    pub fn reset(&mut self) {
        self.open = false;
        self.hold = 0;
        self.power = 0.0;
        self.gain = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn tone(n: usize, amp: f32) -> Vec<f32> {
        (0..n).map(|i| amp * (TAU * 200.0 * i as f32 / 48_000.0).sin()).collect()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn ptt_opens_while_held_and_holds_release() {
        let mut g = MicGate::new(48_000);
        let mut b = tone(4800, 0.5);
        g.process(&mut b);
        assert!(!g.is_open() && peak(&b) == 0.0, "closed by default");
        g.set_ptt(true);
        let mut b = tone(4800, 0.5);
        g.process(&mut b);
        assert!(g.is_open());
        // 5 ms ramp in: first sample tiny, after the ramp full level.
        assert!(b[1].abs() < 0.01);
        assert!(peak(&b[480..]) > 0.49);
        g.set_ptt(false);
        // 150 ms release: still open for the first 100 ms, closed after ~160 ms.
        let mut b = tone(4800, 0.5);
        g.process(&mut b);
        assert!(g.is_open());
        assert!(peak(&b) > 0.49);
        let mut b = tone(4800, 0.5);
        g.process(&mut b);
        assert!(!g.is_open());
        assert_eq!(peak(&b[3000..]), 0.0);
        // Ramp out is smooth.
        let max_step = b.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(max_step < 0.05);
    }

    #[test]
    fn always_open_passes_everything() {
        let mut g = MicGate::new(48_000);
        g.set_mode(GateMode::AlwaysOpen);
        let input = tone(4800, 0.001);
        let mut b = input.clone();
        g.process(&mut b);
        assert!(g.is_open());
        for i in 240..b.len() {
            assert_eq!(b[i], input[i]);
        }
    }

    #[test]
    fn voice_activity_opens_above_threshold_and_releases() {
        let mut g = MicGate::new(48_000);
        g.set_mode(GateMode::VoiceActivity);
        g.set_vad_threshold_db(-30.0);
        g.set_release_ms(100);
        // −50 dBFS: below threshold, gate stays shut.
        let mut quiet = tone(9600, 0.0045);
        g.process(&mut quiet);
        assert!(!g.is_open() && peak(&quiet) == 0.0);
        // −10 dBFS speech: opens within a few ms.
        let mut loud = tone(9600, 0.45);
        g.process(&mut loud);
        assert!(g.is_open());
        assert!(peak(&loud[960..]) > 0.44);
        // Back to quiet: open for the 100 ms hang (plus level decay), then closed.
        let mut tail = tone(48_000, 0.0045);
        g.process(&mut tail);
        assert!(!g.is_open());
        assert!(peak(&tail[..2400]) > 0.004, "held open during the release");
        assert_eq!(peak(&tail[24_000..]), 0.0);
    }

    #[test]
    fn hysteresis_keeps_gate_open_slightly_below_threshold() {
        let mut g = MicGate::new(48_000);
        g.set_mode(GateMode::VoiceActivity);
        g.set_vad_threshold_db(-30.0);
        g.set_release_ms(0);
        let mut b = tone(4800, 0.1); // RMS ≈ −23 dBFS
        g.process(&mut b);
        assert!(g.is_open());
        let mut b = tone(48_000, 0.035); // RMS ≈ −32 dBFS: within 3 dB
        g.process(&mut b);
        assert!(g.is_open());
        let mut b = tone(48_000, 0.01); // RMS ≈ −43 dBFS
        g.process(&mut b);
        assert!(!g.is_open());
    }

    #[test]
    fn sanitizes_and_clamps_settings() {
        let mut g = MicGate::new(48_000);
        g.set_mode(GateMode::AlwaysOpen);
        g.set_vad_threshold_db(f32::NAN);
        g.set_release_ms(u32::MAX);
        let mut b = vec![f32::NAN, f32::INFINITY, 1.0];
        g.process(&mut b);
        assert!(b.iter().all(|v| v.is_finite()));
        g.reset();
        assert!(!g.is_open());
        assert_eq!(g.gain(), 0.0);
    }
}
