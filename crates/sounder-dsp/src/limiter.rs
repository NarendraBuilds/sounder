//! Always-on lookahead peak limiter on the virtual-mic output (PRD §11.3: protects teammates' ears).
//!
//! Gain computer:
//! 1. per sample, the gain that would put that sample exactly on the ceiling (`≤ 1`);
//! 2. the minimum of that over the lookahead window (`L + 1` samples, monotonic deque);
//! 3. instant attack / 50 ms exponential release on that minimum;
//! 4. a moving average over the same `L + 1` samples, which turns the instant attack into a
//!    smooth ramp spread over the lookahead.
//!
//! The signal is delayed by `L` (~1.5 ms). Every gain value averaged in step 4 is at most the
//! gain required by the delayed sample, so the result can never exceed the ceiling; a final clamp
//! guards against rounding.

use crate::util::{DelayLine, db_to_gain, gain_to_db, one_pole_coef, sanitize};

/// Lookahead, milliseconds.
pub const LOOKAHEAD_MS: f32 = 1.5;
/// Release time constant, milliseconds.
pub const RELEASE_MS: f32 = 50.0;
/// Lowest accepted ceiling, dBFS.
pub const MIN_CEILING_DB: f32 = -60.0;
/// Highest accepted ceiling, dBFS.
pub const MAX_CEILING_DB: f32 = 0.0;

/// Fixed-capacity sliding-window minimum (monotonic deque of `(time, value)`).
struct SlidingMin {
    times: Vec<u64>,
    values: Vec<f32>,
    mask: usize,
    head: usize,
    len: usize,
    window: u64,
}

impl SlidingMin {
    fn new(window: usize) -> Self {
        let cap = (window + 1).next_power_of_two();
        Self { times: vec![0; cap], values: vec![1.0; cap], mask: cap - 1, head: 0, len: 0, window: window as u64 }
    }

    /// Add the value at time `t` and return the minimum over `(t − window, t]`.
    #[inline]
    fn push(&mut self, t: u64, v: f32) -> f32 {
        while self.len > 0 && self.values[(self.head + self.len - 1) & self.mask] >= v {
            self.len -= 1;
        }
        let slot = (self.head + self.len) & self.mask;
        self.times[slot] = t;
        self.values[slot] = v;
        self.len += 1;
        while t - self.times[self.head] >= self.window {
            self.head = (self.head + 1) & self.mask;
            self.len -= 1;
        }
        self.values[self.head]
    }

    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }
}

/// Brick-wall lookahead limiter. Never lets a sample exceed the ceiling.
pub struct Limiter {
    ceiling: f32,
    sample_rate: u32,
    reduction_db: f32,
    lookahead: usize,
    window: usize,
    release: f32,
    time: u64,
    min: SlidingMin,
    env: f32,
    /// Ring of the last `window` envelope values for the moving average.
    avg_ring: Vec<f32>,
    avg_pos: usize,
    avg_sum: f64,
    delay: DelayLine,
}

fn ceiling_gain(ceiling_db: f32) -> f32 {
    let db = if ceiling_db.is_finite() { ceiling_db.clamp(MIN_CEILING_DB, MAX_CEILING_DB) } else { -1.0 };
    db_to_gain(db)
}

impl Limiter {
    /// `ceiling_db` in dBFS (e.g. -1.0), clamped to −60..=0 (NaN → −1). Lookahead is ~1.5 ms.
    pub fn new(sample_rate: u32, ceiling_db: f32) -> Self {
        let sr = sample_rate.max(1);
        let lookahead = ((LOOKAHEAD_MS * 0.001 * sr as f32).round() as usize).max(1);
        let window = lookahead + 1;
        Self {
            ceiling: ceiling_gain(ceiling_db),
            sample_rate: sr,
            reduction_db: 0.0,
            lookahead,
            window,
            release: one_pole_coef(RELEASE_MS, sr),
            time: 0,
            min: SlidingMin::new(window),
            env: 1.0,
            avg_ring: vec![1.0; window],
            avg_pos: 0,
            avg_sum: window as f64,
            delay: DelayLine::new(lookahead),
        }
    }

    /// Change the ceiling (clamped like [`Limiter::new`]); takes effect immediately.
    pub fn set_ceiling_db(&mut self, ceiling_db: f32) {
        self.ceiling = ceiling_gain(ceiling_db);
    }

    /// Current ceiling, dBFS.
    pub fn ceiling_db(&self) -> f32 {
        gain_to_db(self.ceiling)
    }

    /// Limit `buf` in place (output delayed by [`Limiter::latency_samples`]).
    pub fn process(&mut self, buf: &mut [f32]) {
        let c = self.ceiling;
        let mut min_gain = 1.0f32;
        for x in buf.iter_mut() {
            let v = sanitize(*x);
            let a = v.abs();
            let required = if a > c { c / a } else { 1.0 };
            let m = self.min.push(self.time, required);
            self.time += 1;
            self.env = if m < self.env { m } else { m + self.release * (self.env - m) };
            // Moving average of the envelope over the window.
            let old = self.avg_ring[self.avg_pos];
            self.avg_ring[self.avg_pos] = self.env;
            self.avg_pos += 1;
            if self.avg_pos == self.window {
                self.avg_pos = 0;
                // Re-sum once per window so rounding error can't accumulate.
                self.avg_sum = self.avg_ring.iter().map(|&g| g as f64).sum();
            } else {
                self.avg_sum += self.env as f64 - old as f64;
            }
            let g = ((self.avg_sum / self.window as f64) as f32).clamp(0.0, 1.0);
            min_gain = min_gain.min(g);
            self.delay.push(v);
            let delayed = self.delay.read(self.lookahead);
            *x = (delayed * g).clamp(-c, c);
        }
        if !buf.is_empty() {
            self.reduction_db = -gain_to_db(min_gain).min(0.0);
        }
    }

    /// Largest gain reduction applied during the last [`Limiter::process`] call, dB (>= 0).
    pub fn reduction_db(&self) -> f32 {
        self.reduction_db
    }

    /// Lookahead delay in samples (72 at 48 kHz).
    pub fn latency_samples(&self) -> usize {
        self.lookahead
    }

    /// Sample rate given at construction.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Clear the delay line and gain state (no reallocation).
    pub fn reset(&mut self) {
        self.reduction_db = 0.0;
        self.time = 0;
        self.min.clear();
        self.env = 1.0;
        self.avg_ring.fill(1.0);
        self.avg_pos = 0;
        self.avg_sum = self.window as f64;
        self.delay.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::Rng;
    use std::f32::consts::TAU;

    #[test]
    fn never_exceeds_ceiling_on_hot_noise_and_transients() {
        for ceiling_db in [-1.0f32, -0.1, -6.0] {
            let mut lim = Limiter::new(48_000, ceiling_db);
            let c = db_to_gain(ceiling_db);
            let mut r = Rng::new(11);
            // +20 dB over full scale: noise, then sparse transients, then a loud sine.
            let mut b: Vec<f32> = (0..48_000).map(|_| 10.0 * r.bipolar()).collect();
            for (i, v) in b.iter_mut().enumerate() {
                if i % 997 == 0 {
                    *v = 10.0;
                } else if i > 24_000 {
                    *v *= 0.01;
                }
            }
            b.extend((0..24_000).map(|n| 10.0 * (TAU * 100.0 * n as f32 / 48_000.0).sin()));
            for chunk in b.chunks_mut(480) {
                lim.process(chunk);
            }
            let peak = b.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak <= c, "{ceiling_db}: peak {peak} > {c}");
            assert!(lim.reduction_db() > 15.0);
        }
    }

    #[test]
    fn transparent_below_ceiling_and_delayed_by_lookahead() {
        let mut lim = Limiter::new(48_000, -1.0);
        assert_eq!(lim.latency_samples(), 72);
        let input: Vec<f32> = (0..4800).map(|n| 0.5 * (TAU * 440.0 * n as f32 / 48_000.0).sin()).collect();
        let mut b = input.clone();
        lim.process(&mut b);
        for i in 72..b.len() {
            assert!((b[i] - input[i - 72]).abs() < 1e-6);
        }
        assert_eq!(lim.reduction_db(), 0.0);
    }

    #[test]
    fn single_spike_gets_smooth_gain_and_recovers() {
        let mut lim = Limiter::new(48_000, -1.0);
        let mut b = vec![0.25f32; 48_000];
        b[10_000] = 4.0;
        let orig = b.clone();
        lim.process(&mut b);
        let c = db_to_gain(-1.0);
        assert!(b[10_072].abs() <= c + 1e-6);
        // Gain ramps down over the lookahead instead of jumping.
        let gains: Vec<f32> = (9_990..10_072).map(|i| b[i + 72] / orig[i]).collect();
        for w in gains.windows(2) {
            assert!((w[1] - w[0]).abs() < 0.05);
        }
        // Recovered to unity well after the release.
        assert!((b[47_000] - 0.25).abs() < 1e-3);
    }

    #[test]
    fn nan_and_ceiling_edges() {
        let mut lim = Limiter::new(48_000, f32::NAN);
        assert!((lim.ceiling_db() + 1.0).abs() < 1e-3);
        lim.set_ceiling_db(10.0);
        assert!(lim.ceiling_db().abs() < 1e-3);
        let mut b = vec![f32::NAN, f32::INFINITY, -f32::INFINITY, 3.0];
        b.extend(std::iter::repeat_n(0.0, 200));
        lim.process(&mut b);
        assert!(b.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        lim.reset();
        let mut z = vec![0.0f32; 200];
        lim.process(&mut z);
        assert!(z.iter().all(|v| *v == 0.0));
    }
}
