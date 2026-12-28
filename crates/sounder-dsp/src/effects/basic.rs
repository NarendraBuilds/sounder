//! Simple memoryless / oscillator effects: `Gain`, `Tremolo`, `RingMod`, `Bitcrush`.

use std::f32::consts::TAU;

use crate::Processor;
use crate::util::{db_to_gain, sanitize};

/// Static gain.
pub struct GainFx {
    gain: f32,
}

impl GainFx {
    /// `db` is applied as a linear factor.
    pub fn new(db: f32) -> Self {
        Self { gain: db_to_gain(db) }
    }
}

impl Processor for GainFx {
    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            *x = sanitize(sanitize(*x) * self.gain);
        }
    }

    fn reset(&mut self) {}
}

/// Sine LFO phase accumulator in cycles (0..1).
#[derive(Debug, Clone)]
pub(crate) struct Lfo {
    phase: f32,
    inc: f32,
}

impl Lfo {
    pub(crate) fn new(sample_rate: u32, hz: f32, phase: f32) -> Self {
        Self { phase: phase.rem_euclid(1.0), inc: hz.max(0.0) / sample_rate.max(1) as f32 }
    }

    /// Advance one sample and return `sin(2π·phase)`.
    #[inline]
    pub(crate) fn tick(&mut self) -> f32 {
        let v = (TAU * self.phase).sin();
        self.phase += self.inc;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        v
    }

    pub(crate) fn reset(&mut self, phase: f32) {
        self.phase = phase.rem_euclid(1.0);
    }
}

/// Amplitude modulation: `gain = 1 - depth·(1 - cos)/2`, so `depth = 1` fully mutes at the trough.
pub struct Tremolo {
    lfo: Lfo,
    depth: f32,
}

impl Tremolo {
    /// `rate_hz` LFO rate, `depth` 0..=1.
    pub fn new(sample_rate: u32, rate_hz: f32, depth: f32) -> Self {
        // Start at phase 0.25 (sin = 1 → gain 1) so the effect fades in instead of starting muted.
        Self { lfo: Lfo::new(sample_rate, rate_hz, 0.25), depth: depth.clamp(0.0, 1.0) }
    }
}

impl Processor for Tremolo {
    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let m = 0.5 + 0.5 * self.lfo.tick();
            *x = sanitize(sanitize(*x) * (1.0 - self.depth * (1.0 - m)));
        }
    }

    fn reset(&mut self) {
        self.lfo.reset(0.25);
    }
}

/// Ring modulator: multiplies the signal with a sine carrier.
pub struct RingMod {
    osc: Lfo,
    mix: f32,
}

impl RingMod {
    /// Carrier `freq_hz` (clamped below Nyquist), wet/dry `mix`.
    pub fn new(sample_rate: u32, freq_hz: f32, mix: f32) -> Self {
        let f = freq_hz.clamp(0.0, 0.49 * sample_rate as f32);
        Self { osc: Lfo::new(sample_rate, f, 0.0), mix: mix.clamp(0.0, 1.0) }
    }
}

impl Processor for RingMod {
    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let d = sanitize(*x);
            let w = d * self.osc.tick();
            *x = sanitize(super::blend(d, w, self.mix));
        }
    }

    fn reset(&mut self) {
        self.osc.reset(0.0);
    }
}

/// Bit-depth reduction plus sample-and-hold downsampling.
pub struct Bitcrush {
    levels: f32,
    hold: u32,
    counter: u32,
    held: f32,
    mix: f32,
}

impl Bitcrush {
    /// `bits` 1..=32 (fractional allowed), hold every `downsample` samples (1 = off).
    pub fn new(bits: f32, downsample: u32, mix: f32) -> Self {
        let bits = bits.clamp(1.0, 32.0);
        Self {
            // Quantization step 1/levels; 1 bit gives a sign-like two-level signal.
            levels: 2f32.powf(bits - 1.0).max(1.0),
            hold: downsample.max(1),
            counter: 0,
            held: 0.0,
            mix: mix.clamp(0.0, 1.0),
        }
    }
}

impl Processor for Bitcrush {
    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let d = sanitize(*x);
            if self.counter == 0 {
                let c = d.clamp(-1.0, 1.0);
                self.held = if self.levels >= 1.0e6 { c } else { (c * self.levels).round() / self.levels };
            }
            self.counter += 1;
            if self.counter >= self.hold {
                self.counter = 0;
            }
            *x = sanitize(super::blend(d, self.held, self.mix));
        }
    }

    fn reset(&mut self) {
        self.counter = 0;
        self.held = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_applies_db() {
        let mut g = GainFx::new(-6.0206);
        let mut b = [1.0f32, -0.5, f32::NAN];
        g.process(&mut b);
        assert!((b[0] - 0.5).abs() < 1e-3);
        assert!((b[1] + 0.25).abs() < 1e-3);
        assert_eq!(b[2], 0.0);
    }

    #[test]
    fn tremolo_depth_bounds() {
        let mut t = Tremolo::new(48_000, 5.0, 1.0);
        let mut b = vec![1.0f32; 48_000];
        t.process(&mut b);
        let min = b.iter().cloned().fold(f32::MAX, f32::min);
        let max = b.iter().cloned().fold(f32::MIN, f32::max);
        assert!(min < 0.01 && max > 0.99 && max <= 1.0);
        assert!((b[0] - 1.0).abs() < 1e-3, "starts at full gain");
    }

    #[test]
    fn ring_mod_full_mix_is_product() {
        let mut r = RingMod::new(48_000, 1000.0, 1.0);
        let mut b = vec![1.0f32; 48];
        r.process(&mut b);
        for (n, y) in b.iter().enumerate() {
            let expect = (TAU * 1000.0 * n as f32 / 48_000.0).sin();
            assert!((y - expect).abs() < 1e-3);
        }
    }

    #[test]
    fn bitcrush_quantizes_and_holds() {
        let mut c = Bitcrush::new(2.0, 4, 1.0);
        let mut b: Vec<f32> = (0..16).map(|i| i as f32 / 16.0).collect();
        c.process(&mut b);
        // Levels at multiples of 0.5, each held for 4 samples.
        for chunk in b.chunks(4) {
            assert!(chunk.iter().all(|&v| v == chunk[0]));
            assert!(((chunk[0] * 2.0).round() - chunk[0] * 2.0).abs() < 1e-6);
        }
    }
}
