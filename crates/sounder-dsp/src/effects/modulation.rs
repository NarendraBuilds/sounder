//! Modulated-delay effects: multi-voice `Chorus` and feedback `Flanger`.

use super::basic::Lfo;
use crate::Processor;
use crate::util::{DelayLine, flush_denormal, sanitize, soft_limit};

/// Maximum chorus voices.
pub const MAX_CHORUS_VOICES: usize = 8;

/// Multi-voice chorus. Each voice reads the shared delay line at
/// `delay + depth·(1 + sin)/2`, with LFO phases spread evenly and rates detuned slightly so the
/// voices don't move in lockstep.
pub struct Chorus {
    line: DelayLine,
    lfos: [Lfo; MAX_CHORUS_VOICES],
    voices: usize,
    base: f32,
    depth: f32,
    mix: f32,
    sample_rate: u32,
    rate_hz: f32,
}

impl Chorus {
    /// `rate_hz` LFO rate, `depth_ms` modulation depth, `delay_ms` base delay, `voices` 1..=8.
    pub fn new(sample_rate: u32, rate_hz: f32, depth_ms: f32, delay_ms: f32, voices: usize, mix: f32) -> Self {
        let sr = sample_rate.max(1) as f32;
        let voices = voices.clamp(1, MAX_CHORUS_VOICES);
        let base = (delay_ms.max(0.0) * 0.001 * sr).max(1.0);
        let depth = depth_ms.max(0.0) * 0.001 * sr;
        let line = DelayLine::new((base + depth) as usize + 4);
        Self {
            line,
            lfos: Self::make_lfos(sample_rate, rate_hz, voices),
            voices,
            base,
            depth,
            mix: mix.clamp(0.0, 1.0),
            sample_rate,
            rate_hz,
        }
    }

    fn make_lfos(sample_rate: u32, rate_hz: f32, voices: usize) -> [Lfo; MAX_CHORUS_VOICES] {
        std::array::from_fn(|i| {
            let detune = 1.0 + 0.071 * i as f32;
            Lfo::new(sample_rate, rate_hz * detune, i as f32 / voices as f32)
        })
    }
}

impl Processor for Chorus {
    fn process(&mut self, buf: &mut [f32]) {
        let norm = 1.0 / self.voices as f32;
        for x in buf.iter_mut() {
            let d = sanitize(*x);
            self.line.push(d);
            let mut wet = 0.0;
            for lfo in &mut self.lfos[..self.voices] {
                let m = 0.5 + 0.5 * lfo.tick();
                wet += self.line.read_frac(self.base + self.depth * m);
            }
            *x = sanitize(super::blend(d, wet * norm, self.mix));
        }
    }

    fn reset(&mut self) {
        self.line.clear();
        self.lfos = Self::make_lfos(self.sample_rate, self.rate_hz, self.voices);
    }
}

/// Flanger: a short modulated delay with feedback (soft-limited so it can't blow up).
pub struct Flanger {
    line: DelayLine,
    lfo: Lfo,
    base: f32,
    depth: f32,
    feedback: f32,
    fb_state: f32,
    mix: f32,
}

impl Flanger {
    /// `delay_ms` base delay, `depth_ms` sweep depth, `feedback` −0.99..=0.99.
    pub fn new(sample_rate: u32, rate_hz: f32, depth_ms: f32, delay_ms: f32, feedback: f32, mix: f32) -> Self {
        let sr = sample_rate.max(1) as f32;
        let base = (delay_ms.max(0.0) * 0.001 * sr).max(1.0);
        let depth = depth_ms.max(0.0) * 0.001 * sr;
        Self {
            line: DelayLine::new((base + depth) as usize + 4),
            lfo: Lfo::new(sample_rate, rate_hz, 0.0),
            base,
            depth,
            feedback: feedback.clamp(-0.99, 0.99),
            fb_state: 0.0,
            mix: mix.clamp(0.0, 1.0),
        }
    }
}

impl Processor for Flanger {
    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let d = sanitize(*x);
            self.line.push(soft_limit(d + self.feedback * self.fb_state, 4.0));
            let m = 0.5 + 0.5 * self.lfo.tick();
            let y = self.line.read_frac(self.base + self.depth * m);
            self.fb_state = flush_denormal(y);
            *x = sanitize(super::blend(d, y, self.mix));
        }
    }

    fn reset(&mut self) {
        self.line.clear();
        self.lfo.reset(0.0);
        self.fb_state = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chorus_with_zero_depth_is_a_delay() {
        let mut c = Chorus::new(48_000, 1.0, 0.0, 10.0, 3, 1.0);
        let mut b = vec![0.0f32; 1000];
        b[0] = 1.0;
        c.process(&mut b);
        assert!((b[480] - 1.0).abs() < 1e-4, "{}", b[480]);
    }

    #[test]
    fn flanger_feedback_is_bounded() {
        let mut f = Flanger::new(48_000, 0.3, 3.0, 2.0, 0.99, 0.5);
        let mut b = vec![1.0f32; 48_000];
        f.process(&mut b);
        assert!(b.iter().all(|v| v.is_finite() && v.abs() <= 8.0));
    }
}
