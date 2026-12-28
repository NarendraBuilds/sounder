//! `SubHarmonic`: analog-style octave divider.
//!
//! The input is lowpassed at `cutoff_hz`; a flip-flop toggles on every positive-going zero
//! crossing of that band (with envelope-relative hysteresis so noise can't chatter it), and the
//! band is multiplied by the ±1 flip-flop state. Because the toggles happen at zero crossings the
//! product is continuous, its fundamental is half the input's, and it inherits the input's
//! envelope. A final lowpass smooths the result before it is added to the dry voice.

use sounder_model::FilterKind;

use super::biquad::{Biquad, cascade_tick};
use crate::Processor;
use crate::util::{flush_denormal, one_pole_coef, sanitize};

/// Octave-down synthesizer.
pub struct SubHarmonic {
    pre: [Biquad; 2],
    post: [Biquad; 2],
    env: f32,
    env_release: f32,
    armed: bool,
    sign: f32,
    amount: f32,
}

impl SubHarmonic {
    /// `amount` 0..=2 (level of the sub relative to the band it is derived from), `cutoff_hz`
    /// upper edge of the tracked band.
    pub fn new(sample_rate: u32, amount: f32, cutoff_hz: f32) -> Self {
        let f = super::clamp_hz(cutoff_hz, sample_rate);
        let post_f = super::clamp_hz(cutoff_hz * 0.6, sample_rate);
        let lp = |hz| Biquad::design(FilterKind::LowPass, sample_rate, hz, 0.707, 0.0);
        Self {
            pre: [lp(f), lp(f)],
            post: [lp(post_f), lp(post_f)],
            env: 0.0,
            env_release: one_pole_coef(30.0, sample_rate),
            armed: false,
            sign: 1.0,
            amount: amount.clamp(0.0, 2.0),
        }
    }
}

impl Processor for SubHarmonic {
    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let d = sanitize(*x);
            let band = cascade_tick(&mut self.pre, d);
            let a = band.abs();
            self.env = flush_denormal(if a > self.env { a } else { a + self.env_release * (self.env - a) });
            let hysteresis = 0.1 * self.env;
            if band < -hysteresis {
                self.armed = true;
            } else if self.armed && band >= 0.0 {
                self.armed = false;
                self.sign = -self.sign;
            }
            let sub = cascade_tick(&mut self.post, band * self.sign);
            *x = sanitize(d + self.amount * sub);
        }
    }

    fn reset(&mut self) {
        self.pre.iter_mut().for_each(Biquad::reset);
        self.post.iter_mut().for_each(Biquad::reset);
        self.env = 0.0;
        self.armed = false;
        self.sign = 1.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn tone_power(x: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (n, v) in x.iter().enumerate() {
            let p = TAU * hz * n as f32 / 48_000.0;
            re += v * p.cos();
            im += v * p.sin();
        }
        (re * re + im * im) / (x.len() as f32).powi(2)
    }

    #[test]
    fn creates_octave_below() {
        let mut s = SubHarmonic::new(48_000, 1.0, 300.0);
        let mut b: Vec<f32> = (0..48_000).map(|n| 0.5 * (TAU * 160.0 * n as f32 / 48_000.0).sin()).collect();
        let before = tone_power(&b[9600..], 80.0);
        s.process(&mut b);
        let after = tone_power(&b[9600..], 80.0);
        assert!(after > before * 1000.0 && after > 1e-3, "before {before} after {after}");
        assert!(b.iter().all(|v| v.is_finite() && v.abs() < 2.0));
    }

    #[test]
    fn silence_in_silence_out() {
        let mut s = SubHarmonic::new(48_000, 2.0, 120.0);
        let mut b = vec![0.0f32; 4800];
        s.process(&mut b);
        assert!(b.iter().all(|v| *v == 0.0));
    }
}
