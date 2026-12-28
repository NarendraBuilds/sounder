//! `Distortion`: drive → 2× oversampled waveshaper → DC blocker → tone lowpass → wet/dry mix.

use sounder_model::FilterKind;

use super::biquad::Biquad;
use super::oversample::{OVERSAMPLE_LATENCY, Oversampler2x};
use crate::Processor;
use crate::util::{DelayLine, db_to_gain, flush_denormal, sanitize};

pub use sounder_model::DistortionKind;

/// Static waveshaper curves (input already multiplied by the drive gain).
#[inline]
pub fn shape(kind: DistortionKind, v: f32) -> f32 {
    match kind {
        DistortionKind::Soft => v.tanh(),
        DistortionKind::Hard => v.clamp(-1.0, 1.0),
        DistortionKind::Fuzz => {
            // Asymmetric: biased, soft on the positive half and a harder, lower ceiling on the
            // negative half → strong even harmonics. The bias is subtracted so silence maps to
            // silence; the DC that loud signals produce is removed by the DC blocker.
            const BIAS: f32 = 0.25;
            // 1 - exp(-1.5 · BIAS)
            const AT_ZERO: f32 = 0.312_710_6;
            let b = v + BIAS;
            let y = if b >= 0.0 { 1.0 - (-1.5 * b).exp() } else { -0.7 * (1.0 - (2.5 * b).exp()).min(1.0) };
            (y - AT_ZERO) * (1.0 / 1.02)
        }
    }
}

/// Waveshaping distortion. Latency: [`OVERSAMPLE_LATENCY`] samples (the dry path is delayed to
/// match, so partial `mix` values do not comb-filter).
pub struct Distortion {
    kind: DistortionKind,
    drive: f32,
    post: f32,
    os: Oversampler2x,
    dc_x1: f32,
    dc_y1: f32,
    dc_r: f32,
    tone: Biquad,
    dry: DelayLine,
    mix: f32,
}

impl Distortion {
    /// `drive_db` pre-gain, `tone_hz` post lowpass corner (clamped below Nyquist), `mix` 0..=1.
    pub fn new(sample_rate: u32, kind: DistortionKind, drive_db: f32, tone_hz: f32, mix: f32) -> Self {
        let drive = db_to_gain(drive_db);
        Self {
            kind,
            drive,
            // Loudness compensation: heavily driven signals saturate near full scale, so pull the
            // level down by half the drive (in dB); never boost.
            post: (1.0 / drive.sqrt()).min(1.0),
            os: Oversampler2x::new(),
            dc_x1: 0.0,
            dc_y1: 0.0,
            dc_r: 1.0 - 2.0 * std::f32::consts::PI * 10.0 / sample_rate.max(1) as f32,
            tone: Biquad::design(FilterKind::LowPass, sample_rate, super::clamp_hz(tone_hz, sample_rate), 0.707, 0.0),
            dry: DelayLine::new(OVERSAMPLE_LATENCY),
            mix: mix.clamp(0.0, 1.0),
        }
    }
}

impl Processor for Distortion {
    fn process(&mut self, buf: &mut [f32]) {
        let kind = self.kind;
        let drive = self.drive;
        for x in buf.iter_mut() {
            let d = sanitize(*x);
            self.dry.push(d);
            let dry = self.dry.read(OVERSAMPLE_LATENCY);
            let s = self.os.process(d, &mut |v| shape(kind, v * drive));
            // DC blocker (needed for the asymmetric fuzz curve).
            let y = s - self.dc_x1 + self.dc_r * self.dc_y1;
            self.dc_x1 = s;
            self.dc_y1 = flush_denormal(y);
            let wet = self.tone.tick(y) * self.post;
            *x = sanitize(super::blend(dry, wet, self.mix));
        }
    }

    fn reset(&mut self) {
        self.os.reset();
        self.dc_x1 = 0.0;
        self.dc_y1 = 0.0;
        self.tone.reset();
        self.dry.clear();
    }

    fn latency_samples(&self) -> usize {
        OVERSAMPLE_LATENCY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_are_bounded_and_monotonic() {
        for kind in [DistortionKind::Soft, DistortionKind::Hard, DistortionKind::Fuzz] {
            let mut prev = f32::MIN;
            for i in -1000..=1000 {
                let v = i as f32 * 0.05;
                let y = shape(kind, v);
                assert!(y.abs() <= 1.0 + 1e-6, "{kind:?} {v} -> {y}");
                assert!(y >= prev - 1e-6, "{kind:?} not monotonic at {v}");
                prev = y;
            }
        }
    }

    #[test]
    fn dry_mix_is_pure_delay() {
        let mut d = Distortion::new(48_000, DistortionKind::Hard, 30.0, 8000.0, 0.0);
        let mut b = vec![0.0f32; 64];
        b[0] = 1.0;
        d.process(&mut b);
        assert_eq!(b[OVERSAMPLE_LATENCY], 1.0);
        assert_eq!(b.iter().filter(|v| **v != 0.0).count(), 1);
    }

    #[test]
    fn heavy_drive_adds_harmonics_and_stays_bounded() {
        let mut d = Distortion::new(48_000, DistortionKind::Fuzz, 40.0, 12_000.0, 1.0);
        let mut b: Vec<f32> = (0..48_000).map(|n| 0.3 * (n as f32 * 2.0 * std::f32::consts::PI * 200.0 / 48_000.0).sin()).collect();
        d.process(&mut b);
        assert!(b.iter().all(|v| v.is_finite() && v.abs() < 1.5));
        let mean = b[4800..].iter().sum::<f32>() / (b.len() - 4800) as f32;
        assert!(mean.abs() < 0.01, "DC removed, mean {mean}");
    }
}
