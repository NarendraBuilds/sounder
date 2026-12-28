//! Channel vocoder: the voice (modulator) is split into log-spaced bands whose envelopes shape
//! the same bands of a synthetic carrier (band-limited saw/square, or white noise).
//!
//! Each carrier band is normalized by its own envelope before modulation, so the output has the
//! voice's spectral envelope regardless of the carrier's spectral tilt.

use sounder_model::{CarrierKind, FilterKind};

use super::biquad::{Biquad, cascade_tick};
use crate::Processor;
use crate::util::{Rng, flush_denormal, one_pole_coef, sanitize, soft_limit};

/// Fewest bands accepted.
pub const MIN_BANDS: usize = 4;
/// Most bands accepted.
pub const MAX_BANDS: usize = 32;
const LOW_HZ: f32 = 90.0;
const HIGH_HZ: f32 = 8000.0;
/// Output trim so a typical voice comes out near its input level.
const OUTPUT_GAIN: f32 = 1.4;

/// Band-limited oscillator / noise source.
struct Carrier {
    kind: CarrierKind,
    phase: f32,
    inc: f32,
    rng: Rng,
}

/// PolyBLEP residual for a discontinuity at phase 0 (`t` in cycles, `dt` = increment).
#[inline]
fn poly_blep(t: f32, dt: f32) -> f32 {
    if dt <= 0.0 {
        0.0
    } else if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

impl Carrier {
    fn new(sample_rate: u32, kind: CarrierKind, hz: f32) -> Self {
        let inc = (hz.max(1.0) / sample_rate.max(1) as f32).min(0.45);
        Self { kind, phase: 0.0, inc, rng: Rng::new(0x5EED_C0DE) }
    }

    #[inline]
    fn tick(&mut self) -> f32 {
        let t = self.phase;
        let dt = self.inc;
        let v = match self.kind {
            CarrierKind::Saw => 2.0 * t - 1.0 - poly_blep(t, dt),
            CarrierKind::Square => {
                let naive = if t < 0.5 { 1.0 } else { -1.0 };
                naive + poly_blep(t, dt) - poly_blep((t + 0.5).fract(), dt)
            }
            CarrierKind::Noise => self.rng.bipolar(),
        };
        self.phase += dt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        v
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        self.rng = Rng::new(0x5EED_C0DE);
    }
}

/// One analysis/synthesis band.
struct Band {
    modulator: [Biquad; 2],
    carrier: [Biquad; 2],
    mod_env: f32,
    car_env: f32,
}

impl Band {
    fn reset(&mut self) {
        self.modulator.iter_mut().for_each(Biquad::reset);
        self.carrier.iter_mut().for_each(Biquad::reset);
        self.mod_env = 0.0;
        self.car_env = 0.0;
    }
}

/// Channel vocoder ("robot").
pub struct Vocoder {
    bands: Vec<Band>,
    carrier: Carrier,
    attack: f32,
    release: f32,
    car_coef: f32,
    mix: f32,
}

impl Vocoder {
    /// `bands` is clamped to [`MIN_BANDS`]..=[`MAX_BANDS`]; band centres are log-spaced from
    /// 90 Hz to min(8 kHz, 0.45·fs).
    pub fn new(sample_rate: u32, carrier: CarrierKind, carrier_hz: f32, bands: usize, mix: f32) -> Self {
        let count = bands.clamp(MIN_BANDS, MAX_BANDS);
        let high = HIGH_HZ.min(0.45 * sample_rate as f32).max(LOW_HZ * 2.0);
        let step = (high / LOW_HZ).powf(1.0 / (count - 1) as f32);
        // Bandwidth of one band in octaves → Q, so adjacent bands meet near −3 dB per section.
        let bw_oct = step.log2();
        let q = (2f32.powf(bw_oct).sqrt() / (2f32.powf(bw_oct) - 1.0)).clamp(0.5, 30.0);
        let mut list = Vec::with_capacity(count);
        for i in 0..count {
            let f = LOW_HZ * step.powi(i as i32);
            let design = || Biquad::design(FilterKind::BandPass, sample_rate, f, q, 0.0);
            list.push(Band { modulator: [design(), design()], carrier: [design(), design()], mod_env: 0.0, car_env: 0.0 });
        }
        Self {
            bands: list,
            carrier: Carrier::new(sample_rate, carrier, carrier_hz),
            attack: one_pole_coef(2.0, sample_rate),
            release: one_pole_coef(25.0, sample_rate),
            car_coef: one_pole_coef(20.0, sample_rate),
            mix: mix.clamp(0.0, 1.0),
        }
    }
}

impl Processor for Vocoder {
    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let d = sanitize(*x);
            let c = self.carrier.tick();
            let mut wet = 0.0;
            for b in &mut self.bands {
                let m = cascade_tick(&mut b.modulator, d);
                let cb = cascade_tick(&mut b.carrier, c);
                let ma = m.abs();
                let coef = if ma > b.mod_env { self.attack } else { self.release };
                b.mod_env = flush_denormal(ma + coef * (b.mod_env - ma));
                let ca = cb.abs();
                b.car_env = flush_denormal(ca + self.car_coef * (b.car_env - ca));
                // Whitened carrier band (gain capped so empty bands below the carrier pitch
                // don't amplify filter noise) times the voice envelope.
                let norm = (1.0 / b.car_env.max(1e-3)).min(30.0);
                wet += cb * norm * b.mod_env;
            }
            let wet = soft_limit(wet * OUTPUT_GAIN, 2.0);
            *x = sanitize(super::blend(d, wet, self.mix));
        }
    }

    fn reset(&mut self) {
        self.bands.iter_mut().for_each(Band::reset);
        self.carrier.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn silent_modulator_gives_silence() {
        let mut v = Vocoder::new(48_000, CarrierKind::Saw, 110.0, 16, 1.0);
        let mut b = vec![0.0f32; 4800];
        v.process(&mut b);
        assert!(b.iter().all(|x| x.abs() < 1e-6));
    }

    #[test]
    fn voice_band_signal_produces_bounded_output_near_input_level() {
        for kind in [CarrierKind::Saw, CarrierKind::Square, CarrierKind::Noise] {
            let mut v = Vocoder::new(48_000, kind, 100.0, 24, 1.0);
            let mut b: Vec<f32> = (0..48_000)
                .map(|n| {
                    let t = n as f32 / 48_000.0;
                    0.2 * (TAU * 150.0 * t).sin() + 0.1 * (TAU * 700.0 * t).sin() + 0.05 * (TAU * 2500.0 * t).sin()
                })
                .collect();
            let in_rms = (b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32).sqrt();
            v.process(&mut b);
            let out_rms = (b[9600..].iter().map(|x| x * x).sum::<f32>() / (b.len() - 9600) as f32).sqrt();
            assert!(b.iter().all(|x| x.is_finite() && x.abs() <= 2.0));
            let ratio_db = 20.0 * (out_rms / in_rms).log10();
            assert!(ratio_db.abs() < 12.0, "{kind:?}: {ratio_db} dB");
        }
    }
}
