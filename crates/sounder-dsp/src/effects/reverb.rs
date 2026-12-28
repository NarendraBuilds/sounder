//! Mono Freeverb (Jezar's public-domain design): predelay → 8 parallel damped lowpass-feedback
//! combs → 4 series allpasses. Delay tunings are the classic 44.1 kHz values rescaled to the
//! running sample rate (≈ 8.8 % longer at 48 kHz) so the room sounds the same.

use crate::Processor;
use crate::util::{DelayLine, flush_denormal, sanitize};

const COMB_TUNING_44K: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_TUNING_44K: [usize; 4] = [556, 441, 341, 225];
const FIXED_GAIN: f32 = 0.015;
const SCALE_ROOM: f32 = 0.28;
const OFFSET_ROOM: f32 = 0.7;
const SCALE_DAMP: f32 = 0.4;
const ALLPASS_FEEDBACK: f32 = 0.5;
/// Freeverb's wet scale (`scalewet = 3`).
const WET_SCALE: f32 = 3.0;

/// Lowpass-feedback comb filter.
struct Comb {
    buf: Vec<f32>,
    pos: usize,
    store: f32,
}

impl Comb {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(1)], pos: 0, store: 0.0 }
    }

    #[inline]
    fn tick(&mut self, x: f32, feedback: f32, damp1: f32, damp2: f32) -> f32 {
        let out = self.buf[self.pos];
        self.store = flush_denormal(out * damp2 + self.store * damp1);
        self.buf[self.pos] = flush_denormal(x + self.store * feedback);
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        out
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
        self.store = 0.0;
    }
}

/// Schroeder allpass (Freeverb flavour).
struct Allpass {
    buf: Vec<f32>,
    pos: usize,
}

impl Allpass {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(1)], pos: 0 }
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let b = self.buf[self.pos];
        let out = b - x;
        self.buf[self.pos] = flush_denormal(x + b * ALLPASS_FEEDBACK);
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        out
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }
}

/// Algorithmic reverb. `room_size` and `damping` are 0..=1.
pub struct Reverb {
    combs: Vec<Comb>,
    allpasses: Vec<Allpass>,
    predelay: DelayLine,
    predelay_samples: usize,
    feedback: f32,
    damp1: f32,
    damp2: f32,
    mix: f32,
}

impl Reverb {
    /// Build the reverb (allocates the delay lines).
    pub fn new(sample_rate: u32, room_size: f32, damping: f32, predelay_ms: f32, mix: f32) -> Self {
        let scale = sample_rate.max(1) as f32 / 44_100.0;
        let tune = |n: usize| ((n as f32 * scale).round() as usize).max(1);
        let damp = damping.clamp(0.0, 1.0) * SCALE_DAMP;
        let predelay_samples = (predelay_ms.max(0.0) * 0.001 * sample_rate as f32).round() as usize;
        Self {
            combs: COMB_TUNING_44K.iter().map(|&n| Comb::new(tune(n))).collect(),
            allpasses: ALLPASS_TUNING_44K.iter().map(|&n| Allpass::new(tune(n))).collect(),
            predelay: DelayLine::new(predelay_samples),
            predelay_samples,
            feedback: room_size.clamp(0.0, 1.0) * SCALE_ROOM + OFFSET_ROOM,
            damp1: damp,
            damp2: 1.0 - damp,
            mix: mix.clamp(0.0, 1.0),
        }
    }
}

impl Processor for Reverb {
    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let d = sanitize(*x);
            self.predelay.push(d);
            let input = self.predelay.read(self.predelay_samples) * FIXED_GAIN;
            let mut acc = 0.0;
            for c in &mut self.combs {
                acc += c.tick(input, self.feedback, self.damp1, self.damp2);
            }
            for a in &mut self.allpasses {
                acc = a.tick(acc);
            }
            *x = sanitize(super::blend(d, acc * WET_SCALE, self.mix));
        }
    }

    fn reset(&mut self) {
        self.combs.iter_mut().for_each(Comb::clear);
        self.allpasses.iter_mut().for_each(Allpass::clear);
        self.predelay.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impulse_tail_decays_and_is_bounded() {
        let mut r = Reverb::new(48_000, 0.9, 0.3, 20.0, 1.0);
        let mut b = vec![0.0f32; 48_000 * 6];
        b[0] = 1.0;
        r.process(&mut b);
        // Nothing before the predelay plus the shortest comb.
        assert!(b[..960].iter().all(|v| v.abs() < 1e-9));
        let early = b[960..48_000].iter().map(|v| v * v).sum::<f32>();
        let late = b[48_000 * 5..].iter().map(|v| v * v).sum::<f32>();
        assert!(early > 0.0 && late < early * 1e-3, "early {early} late {late}");
        assert!(b.iter().all(|v| v.is_finite() && v.abs() < 2.0));
    }

    #[test]
    fn sustained_loud_input_stays_bounded() {
        let mut r = Reverb::new(48_000, 1.0, 0.0, 0.0, 1.0);
        let mut b = vec![1.0f32; 48_000 * 3];
        r.process(&mut b);
        assert!(b.iter().all(|v| v.is_finite() && v.abs() <= 8.0));
    }
}
