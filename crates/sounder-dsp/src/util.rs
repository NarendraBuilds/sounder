//! Small numeric helpers shared by the DSP modules.
//!
//! Everything here is allocation-free after construction and safe to call on the audio thread.

use std::f32::consts::PI;

/// Convert decibels to a linear gain factor.
#[inline]
pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Convert a linear gain factor to decibels. Values at or below 1e-6 (−120 dB) map to −120.
#[inline]
pub fn gain_to_db(gain: f32) -> f32 {
    if gain.is_nan() || gain <= 1e-6 { -120.0 } else { 20.0 * gain.log10() }
}

/// Replace NaN/Inf with 0 and clamp to a sane range so one bad sample can't poison the graph.
#[inline]
pub fn sanitize(x: f32) -> f32 {
    if x.is_finite() { x.clamp(-8.0, 8.0) } else { 0.0 }
}

/// Flush values that are (close to) denormal to zero. Use on recursive filter state so decaying
/// tails don't fall into the slow denormal range on CPUs without FTZ/DAZ.
#[inline]
pub fn flush_denormal(x: f32) -> f32 {
    if x.abs() < 1e-18 { 0.0 } else { x }
}

/// [`flush_denormal`] for `f64` state.
#[inline]
pub fn flush_denormal_f64(x: f64) -> f64 {
    if x.abs() < 1e-30 { 0.0 } else { x }
}

/// Milliseconds to (rounded) samples. Negative or NaN durations map to 0.
pub fn ms_to_samples(ms: f32, sample_rate: u32) -> usize {
    let ms = if ms.is_finite() { ms.max(0.0) } else { 0.0 };
    ((ms / 1000.0) * sample_rate as f32).round() as usize
}

/// Coefficient of a one-pole smoother with time constant `ms` (time to reach ~63 %).
/// `y += (1 - c) * (x - y)`; a non-positive time gives `0.0` (no smoothing).
#[inline]
pub fn one_pole_coef(ms: f32, sample_rate: u32) -> f32 {
    let samples = ms * 0.001 * sample_rate as f32;
    if !samples.is_finite() || samples <= 0.0 { 0.0 } else { (-1.0 / samples).exp() }
}

/// Clamp `x` into `[lo, hi]`, mapping NaN to `fallback`.
#[inline]
pub fn clamp_or(x: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    if x.is_nan() { fallback } else { x.clamp(lo, hi) }
}

/// Smooth saturator used inside feedback loops: exactly linear for `|x| ≤ limit/2`, then a
/// tanh knee (continuous slope) asymptotic to ±`limit`. Keeps feedback paths bounded for any
/// parameter combination without colouring normal-level signals.
#[inline]
pub fn soft_limit(x: f32, limit: f32) -> f32 {
    let knee = 0.5 * limit;
    let a = x.abs();
    if a <= knee { x } else { (knee + knee * ((a - knee) / knee).tanh()).copysign(x) }
}

/// Wrap a phase in radians into `(-π, π]`.
#[inline]
pub fn wrap_phase(p: f32) -> f32 {
    let two_pi = 2.0 * PI;
    let w = p - two_pi * ((p + PI) / two_pi).floor();
    if w <= -PI { w + two_pi } else { w }
}

/// Deterministic, allocation-free PRNG (xorshift64*). Used for noise carriers and the starter pack.
#[derive(Debug, Clone)]
pub struct Rng {
    state: u64,
}

impl Rng {
    /// Create a generator from a seed (any value, including 0, is fine).
    pub fn new(seed: u64) -> Self {
        // splitmix64 scramble so nearby seeds give unrelated streams and 0 is not a fixed point.
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        Self { state: if z == 0 { 0x2545_F491_4F6C_DD1D } else { z } }
    }

    /// Next raw 64-bit value.
    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `[0, 1)`.
    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Uniform in `[-1, 1)` (white noise sample).
    #[inline]
    pub fn bipolar(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }

    /// Uniform in `[lo, hi)`.
    #[inline]
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }
}

/// Fixed-capacity circular delay line with integer and fractional (cubic Hermite) reads.
#[derive(Debug, Clone)]
pub struct DelayLine {
    buf: Vec<f32>,
    mask: usize,
    write: usize,
}

impl DelayLine {
    /// A delay line able to delay by at least `max_delay` samples (allocates).
    pub fn new(max_delay: usize) -> Self {
        // At least 8 slots so `read_frac`'s interpolation window always fits.
        let cap = (max_delay + 4).next_power_of_two().max(8);
        Self { buf: vec![0.0; cap], mask: cap - 1, write: 0 }
    }

    /// Largest delay (in samples) that can be read back.
    pub fn max_delay(&self) -> usize {
        self.buf.len() - 4
    }

    /// Push one sample.
    #[inline]
    pub fn push(&mut self, x: f32) {
        self.buf[self.write] = x;
        self.write = (self.write + 1) & self.mask;
    }

    /// Sample written `delay` pushes ago (`delay = 0` is the most recent sample).
    #[inline]
    pub fn read(&self, delay: usize) -> f32 {
        let d = delay.min(self.max_delay());
        self.buf[(self.write + self.mask - d) & self.mask]
    }

    /// Fractional read with 4-point cubic Hermite interpolation. `delay >= 0`, in samples, where
    /// 0 is the most recent sample.
    #[inline]
    pub fn read_frac(&self, delay: f32) -> f32 {
        let max = (self.max_delay() - 2) as f32;
        let d = if delay.is_finite() { delay.clamp(1.0, max) } else { 1.0 };
        let i = d.floor();
        let f = d - i;
        let i = i as usize;
        let xm1 = self.read(i - 1);
        let x0 = self.read(i);
        let x1 = self.read(i + 1);
        let x2 = self.read(i + 2);
        // Hermite between x0 (delay i) and x1 (delay i+1).
        let c0 = x0;
        let c1 = 0.5 * (x1 - xm1);
        let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
        let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
        ((c3 * f + c2) * f + c1) * f + c0
    }

    /// Zero the contents without reallocating.
    pub fn clear(&mut self) {
        self.buf.fill(0.0);
        self.write = 0;
    }
}

/// Process `buf` in chunks of at most `max` samples (for processors with fixed-size scratch).
#[inline]
pub fn for_chunks(buf: &mut [f32], max: usize, mut f: impl FnMut(&mut [f32])) {
    for chunk in buf.chunks_mut(max.max(1)) {
        f(chunk);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_roundtrip() {
        for db in [-60.0f32, -6.0, 0.0, 6.0, 20.0] {
            assert!((gain_to_db(db_to_gain(db)) - db).abs() < 1e-3);
        }
        assert_eq!(gain_to_db(0.0), -120.0);
        assert_eq!(gain_to_db(f32::NAN), -120.0);
    }

    #[test]
    fn sanitize_handles_non_finite() {
        assert_eq!(sanitize(f32::NAN), 0.0);
        assert_eq!(sanitize(f32::INFINITY), 0.0);
        assert_eq!(sanitize(100.0), 8.0);
        assert_eq!(sanitize(-0.5), -0.5);
    }

    #[test]
    fn wrap_phase_range() {
        for i in -100..100 {
            let p = i as f32 * 0.77;
            let w = wrap_phase(p);
            assert!(w > -PI - 1e-5 && w <= PI + 1e-5, "{p} -> {w}");
            assert!(((p - w) / (2.0 * PI)).fract().abs() < 1e-3 || ((p - w) / (2.0 * PI)).fract().abs() > 0.999);
        }
    }

    #[test]
    fn rng_is_deterministic_and_uniform() {
        let mut a = Rng::new(42);
        let mut b = Rng::new(42);
        let mut sum = 0.0f64;
        for _ in 0..10_000 {
            let x = a.next_f32();
            assert_eq!(x, b.next_f32());
            assert!((0.0..1.0).contains(&x));
            sum += x as f64;
        }
        assert!((sum / 10_000.0 - 0.5).abs() < 0.02);
        assert_ne!(Rng::new(1).next_u64(), Rng::new(2).next_u64());
    }

    #[test]
    fn delay_line_reads() {
        let mut d = DelayLine::new(16);
        for i in 0..20 {
            d.push(i as f32);
        }
        assert_eq!(d.read(0), 19.0);
        assert_eq!(d.read(5), 14.0);
        // Linear ramp: cubic interpolation is exact.
        assert!((d.read_frac(3.25) - 15.75).abs() < 1e-4);
        d.clear();
        assert_eq!(d.read(3), 0.0);
    }

    #[test]
    fn one_pole_coef_edges() {
        assert_eq!(one_pole_coef(0.0, 48_000), 0.0);
        assert_eq!(one_pole_coef(f32::NAN, 48_000), 0.0);
        let c = one_pole_coef(10.0, 48_000);
        assert!(c > 0.99 && c < 1.0);
    }
}
