//! Click-free parameter changes: linear ramps and one-pole envelopes. Real-time safe (no allocation).

/// A value that moves linearly to a new target over a fixed number of samples.
#[derive(Debug, Clone, Copy)]
pub struct Ramp {
    current: f32,
    target: f32,
    step: f32,
    remaining: u32,
}

impl Ramp {
    /// A settled ramp at `value`.
    pub fn new(value: f32) -> Self {
        Self { current: value, target: value, step: 0.0, remaining: 0 }
    }

    /// Head to `target` over `samples` samples (`0` = jump immediately).
    pub fn set(&mut self, target: f32, samples: u32) {
        let target = if target.is_finite() { target } else { 0.0 };
        if samples == 0 || (target - self.current).abs() < 1e-7 {
            self.jump(target);
            return;
        }
        if (target - self.target).abs() < 1e-7 && self.remaining > 0 {
            return; // already heading there
        }
        self.target = target;
        self.remaining = samples;
        self.step = (target - self.current) / samples as f32;
    }

    /// Set the value immediately (no ramp).
    pub fn jump(&mut self, value: f32) {
        self.current = value;
        self.target = value;
        self.step = 0.0;
        self.remaining = 0;
    }

    /// Value the ramp is heading to.
    #[cfg(test)]
    pub fn target(&self) -> f32 {
        self.target
    }

    /// Current value.
    pub fn current(&self) -> f32 {
        self.current
    }

    /// No ramp in progress.
    pub fn is_settled(&self) -> bool {
        self.remaining == 0
    }

    /// Advance one sample and return the new value.
    #[inline]
    pub fn next_value(&mut self) -> f32 {
        if self.remaining > 0 {
            self.remaining -= 1;
            if self.remaining == 0 {
                self.current = self.target;
            } else {
                self.current += self.step;
            }
        }
        self.current
    }

    /// Write the per-sample values for the next `out.len()` samples.
    pub fn fill(&mut self, out: &mut [f32]) {
        if self.is_settled() {
            out.fill(self.current);
        } else {
            for g in out.iter_mut() {
                *g = self.next_value();
            }
        }
    }

    /// Multiply `buf` in place by the ramp.
    pub fn apply(&mut self, buf: &mut [f32]) {
        if self.is_settled() {
            let g = self.current;
            if g == 0.0 {
                buf.fill(0.0);
            } else if g != 1.0 {
                buf.iter_mut().for_each(|x| *x *= g);
            }
        } else {
            for x in buf.iter_mut() {
                *x *= self.next_value();
            }
        }
    }
}

/// One-pole smoothing coefficient for a time constant (`1 - e^(-1/(tau·sr))`).
pub fn one_pole_coeff(tau_s: f32, sample_rate: u32) -> f32 {
    let n = tau_s.max(1e-5) * sample_rate.max(1) as f32;
    1.0 - (-1.0 / n).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramp_reaches_target_exactly() {
        let mut r = Ramp::new(0.0);
        r.set(1.0, 4);
        let vals: Vec<f32> = (0..6).map(|_| r.next_value()).collect();
        assert!((vals[0] - 0.25).abs() < 1e-6);
        assert_eq!(vals[3], 1.0);
        assert_eq!(vals[5], 1.0);
        assert!(r.is_settled());
    }

    #[test]
    fn apply_constant_and_zero() {
        let mut r = Ramp::new(0.5);
        let mut buf = [2.0f32; 4];
        r.apply(&mut buf);
        assert_eq!(buf, [1.0; 4]);
        r.jump(0.0);
        r.apply(&mut buf);
        assert_eq!(buf, [0.0; 4]);
    }

    #[test]
    fn non_finite_target_is_ignored_safely() {
        let mut r = Ramp::new(1.0);
        r.set(f32::NAN, 10);
        assert_eq!(r.target(), 0.0);
    }

    #[test]
    fn coeff_is_sane() {
        let c = one_pole_coeff(0.01, 48_000);
        assert!(c > 0.0 && c < 0.01);
    }
}
