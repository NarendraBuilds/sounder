//! Feedback echo (`Delay`) with a lowpass inside the feedback loop (darker repeats).

use sounder_model::FilterKind;

use super::biquad::Biquad;
use crate::Processor;
use crate::util::{DelayLine, sanitize, soft_limit};

/// Echo: `wet[n] = line[n - T]`, `line[n] = in[n] + feedback · LP(wet[n])`.
pub struct DelayFx {
    line: DelayLine,
    delay: usize,
    feedback: f32,
    lp: Biquad,
    mix: f32,
}

impl DelayFx {
    /// `time_ms` echo time, `feedback` −0.99..=0.99, `lowpass_hz` loop lowpass, `mix` 0..=1.
    pub fn new(sample_rate: u32, time_ms: f32, feedback: f32, lowpass_hz: f32, mix: f32) -> Self {
        let delay = ((time_ms.max(0.0) * 0.001 * sample_rate as f32).round() as usize).max(1);
        Self {
            line: DelayLine::new(delay),
            delay,
            feedback: feedback.clamp(-0.99, 0.99),
            lp: Biquad::design(FilterKind::LowPass, sample_rate, super::clamp_hz(lowpass_hz, sample_rate), 0.707, 0.0),
            mix: mix.clamp(0.0, 1.0),
        }
    }
}

impl Processor for DelayFx {
    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let d = sanitize(*x);
            // `read(delay - 1)` before pushing = the sample pushed `delay` samples ago.
            let wet = self.line.read(self.delay - 1);
            let fb = self.lp.tick(wet) * self.feedback;
            self.line.push(soft_limit(d + fb, 4.0));
            *x = sanitize(super::blend(d, wet, self.mix));
        }
    }

    fn reset(&mut self) {
        self.line.clear();
        self.lp.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echo_arrives_at_time_and_decays() {
        let mut d = DelayFx::new(48_000, 100.0, 0.5, 20_000.0, 1.0);
        let mut b = vec![0.0f32; 48_000];
        b[0] = 1.0;
        d.process(&mut b);
        assert!((b[4800] - 1.0).abs() < 1e-3, "{}", b[4800]);
        // The loop lowpass has unity DC gain, so the second echo's area is the feedback amount.
        let second: f32 = b[9600..9700].iter().sum();
        assert!((second - 0.5).abs() < 0.02, "{second}");
        assert!(b[..4800].iter().all(|v| v.abs() < 1e-6));
    }
}
