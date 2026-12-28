//! RBJ "Audio EQ Cookbook" biquads (all [`FilterKind`]s), plus the `Filter` and `Eq` effects.
//!
//! Coefficients and state are `f64` (transposed direct form II) so low-frequency filters at
//! 48 kHz stay precise; samples are converted at the boundary.

use std::f64::consts::PI;

use sounder_model::FilterKind;

use crate::util::{flush_denormal_f64, sanitize};
use crate::{DspError, Processor};

/// Normalized biquad coefficients (`a0 = 1`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiquadCoefs {
    /// Feed-forward coefficients.
    pub b0: f64,
    /// Feed-forward coefficient for x[n-1].
    pub b1: f64,
    /// Feed-forward coefficient for x[n-2].
    pub b2: f64,
    /// Feedback coefficient for y[n-1].
    pub a1: f64,
    /// Feedback coefficient for y[n-2].
    pub a2: f64,
}

impl BiquadCoefs {
    /// Identity filter.
    pub const IDENTITY: BiquadCoefs = BiquadCoefs { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    /// RBJ cookbook design. `hz` is clamped to (10 Hz, 0.49·fs), `q` to [0.05, 40].
    /// `gain_db` is only used by `Peak`, `LowShelf` and `HighShelf`.
    pub fn design(kind: FilterKind, sample_rate: u32, hz: f32, q: f32, gain_db: f32) -> Self {
        let fs = sample_rate.max(1) as f64;
        let hz = if hz.is_finite() { hz as f64 } else { 1000.0 };
        let f0 = hz.clamp(10.0_f64.min(0.49 * fs), 0.49 * fs);
        let q = if q.is_finite() { (q as f64).clamp(0.05, 40.0) } else { 0.707 };
        let gain_db = if gain_db.is_finite() { (gain_db as f64).clamp(-48.0, 48.0) } else { 0.0 };
        let w0 = 2.0 * PI * f0 / fs;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        let a = 10f64.powf(gain_db / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            FilterKind::LowPass => ((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            FilterKind::HighPass => {
                ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
            }
            FilterKind::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            FilterKind::Notch => (1.0, -2.0 * cos, 1.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            FilterKind::Peak => {
                (1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a)
            }
            FilterKind::LowShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos + s),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - s),
                    (a + 1.0) + (a - 1.0) * cos + s,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - s,
                )
            }
            FilterKind::HighShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos + s),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - s),
                    (a + 1.0) - (a - 1.0) * cos + s,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - s,
                )
            }
        };
        BiquadCoefs { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }

    /// Magnitude response at `hz` (linear), for tests and UI curves.
    pub fn magnitude_at(&self, hz: f32, sample_rate: u32) -> f32 {
        let w = 2.0 * PI * hz as f64 / sample_rate.max(1) as f64;
        let (s1, c1) = w.sin_cos();
        let (s2, c2) = (2.0 * w).sin_cos();
        let nr = self.b0 + self.b1 * c1 + self.b2 * c2;
        let ni = -(self.b1 * s1 + self.b2 * s2);
        let dr = 1.0 + self.a1 * c1 + self.a2 * c2;
        let di = -(self.a1 * s1 + self.a2 * s2);
        (((nr * nr + ni * ni) / (dr * dr + di * di).max(1e-300)).sqrt()) as f32
    }
}

/// One biquad section with its state.
#[derive(Debug, Clone)]
pub struct Biquad {
    c: BiquadCoefs,
    z1: f64,
    z2: f64,
}

impl Default for Biquad {
    fn default() -> Self {
        Self::new(BiquadCoefs::IDENTITY)
    }
}

impl Biquad {
    /// A section with the given coefficients and cleared state.
    pub fn new(c: BiquadCoefs) -> Self {
        Self { c, z1: 0.0, z2: 0.0 }
    }

    /// Convenience: design + construct.
    pub fn design(kind: FilterKind, sample_rate: u32, hz: f32, q: f32, gain_db: f32) -> Self {
        Self::new(BiquadCoefs::design(kind, sample_rate, hz, q, gain_db))
    }

    /// Replace the coefficients, keeping the state (for smooth parameter changes).
    pub fn set_coefs(&mut self, c: BiquadCoefs) {
        self.c = c;
    }

    /// Current coefficients.
    pub fn coefs(&self) -> BiquadCoefs {
        self.c
    }

    /// Filter one sample.
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let c = &self.c;
        let y = c.b0 * x + self.z1;
        self.z1 = flush_denormal_f64(c.b1 * x - c.a1 * y + self.z2);
        self.z2 = flush_denormal_f64(c.b2 * x - c.a2 * y);
        y as f32
    }

    /// Filter a buffer in place.
    pub fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            *x = self.tick(*x);
        }
    }

    /// Clear the state.
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// Run one sample through a series cascade of sections.
#[inline]
pub fn cascade_tick(sections: &mut [Biquad], x: f32) -> f32 {
    sections.iter_mut().fold(x, |v, s| s.tick(v))
}

/// Validated parameters of one filter / EQ band.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandParams {
    /// Filter shape.
    pub kind: FilterKind,
    /// Centre / corner frequency, Hz.
    pub hz: f32,
    /// Quality factor (shelf slope for shelves).
    pub q: f32,
    /// Gain for peak and shelf filters, dB.
    pub gain_db: f32,
}

impl BandParams {
    /// Validate a band (see the ranges in [`crate::effects`]).
    pub fn validated(effect: &str, kind: FilterKind, hz: f32, q: f32, gain_db: f32) -> Result<Self, DspError> {
        Ok(Self {
            kind,
            hz: super::check(effect, "hz", hz, 10.0, 24_000.0)?,
            q: super::check(effect, "q", q, 0.05, 40.0)?,
            gain_db: super::check(effect, "gainDb", gain_db, -48.0, 48.0)?,
        })
    }
}

/// `Filter` (one band) and `Eq` (up to 8 bands in series).
pub struct FilterFx {
    sections: Vec<Biquad>,
}

impl FilterFx {
    /// Build the cascade; frequencies above Nyquist are clamped.
    pub fn new(sample_rate: u32, bands: &[BandParams]) -> Self {
        let sections = bands
            .iter()
            .map(|b| Biquad::design(b.kind, sample_rate, super::clamp_hz(b.hz, sample_rate), b.q, b.gain_db))
            .collect();
        Self { sections }
    }
}

impl Processor for FilterFx {
    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let mut v = sanitize(*x);
            for s in &mut self.sections {
                v = s.tick(v);
            }
            *x = sanitize(v);
        }
    }

    fn reset(&mut self) {
        self.sections.iter_mut().for_each(Biquad::reset);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    fn db(x: f32) -> f32 {
        20.0 * x.log10()
    }

    #[test]
    fn lowpass_highpass_responses() {
        let lp = BiquadCoefs::design(FilterKind::LowPass, SR, 1000.0, 0.707, 0.0);
        assert!(db(lp.magnitude_at(100.0, SR)).abs() < 0.1);
        assert!((db(lp.magnitude_at(1000.0, SR)) + 3.0).abs() < 0.2);
        assert!(db(lp.magnitude_at(10_000.0, SR)) < -35.0);
        let hp = BiquadCoefs::design(FilterKind::HighPass, SR, 1000.0, 0.707, 0.0);
        assert!(db(hp.magnitude_at(10_000.0, SR)).abs() < 0.1);
        assert!(db(hp.magnitude_at(100.0, SR)) < -35.0);
    }

    #[test]
    fn bandpass_notch_peak_shelves() {
        let bp = BiquadCoefs::design(FilterKind::BandPass, SR, 2000.0, 2.0, 0.0);
        assert!(db(bp.magnitude_at(2000.0, SR)).abs() < 0.1);
        assert!(db(bp.magnitude_at(200.0, SR)) < -18.0);
        let notch = BiquadCoefs::design(FilterKind::Notch, SR, 2000.0, 2.0, 0.0);
        assert!(db(notch.magnitude_at(2000.0, SR)) < -40.0);
        assert!(db(notch.magnitude_at(200.0, SR)).abs() < 0.5);
        let peak = BiquadCoefs::design(FilterKind::Peak, SR, 3000.0, 1.0, 6.0);
        assert!((db(peak.magnitude_at(3000.0, SR)) - 6.0).abs() < 0.1);
        assert!(db(peak.magnitude_at(100.0, SR)).abs() < 0.3);
        let ls = BiquadCoefs::design(FilterKind::LowShelf, SR, 200.0, 0.707, 6.0);
        assert!((db(ls.magnitude_at(20.0, SR)) - 6.0).abs() < 0.3);
        assert!(db(ls.magnitude_at(5000.0, SR)).abs() < 0.3);
        let hs = BiquadCoefs::design(FilterKind::HighShelf, SR, 5000.0, 0.707, -6.0);
        assert!((db(hs.magnitude_at(20_000.0, SR)) + 6.0).abs() < 0.5);
        assert!(db(hs.magnitude_at(100.0, SR)).abs() < 0.3);
    }

    #[test]
    fn tick_matches_design_on_sine() {
        let mut f = Biquad::design(FilterKind::LowPass, SR, 500.0, 0.707, 0.0);
        let hz = 2000.0;
        let mut peak = 0.0f32;
        for n in 0..SR as usize {
            let x = (2.0 * std::f32::consts::PI * hz * n as f32 / SR as f32).sin();
            let y = f.tick(x);
            if n > SR as usize / 2 {
                peak = peak.max(y.abs());
            }
        }
        let expect = BiquadCoefs::design(FilterKind::LowPass, SR, 500.0, 0.707, 0.0).magnitude_at(hz, SR);
        assert!((peak - expect).abs() < 0.01, "{peak} vs {expect}");
    }

    #[test]
    fn frequency_above_nyquist_is_clamped() {
        let c = BiquadCoefs::design(FilterKind::LowPass, SR, 100_000.0, 0.707, 0.0);
        assert!(c.b0.is_finite() && c.a1.is_finite());
        let mut fx = FilterFx::new(SR, &[BandParams { kind: FilterKind::Peak, hz: 23_999.0, q: 0.1, gain_db: 48.0 }]);
        let mut buf = vec![1.0f32; 4800];
        fx.process(&mut buf);
        assert!(buf.iter().all(|x| x.is_finite()));
    }
}
