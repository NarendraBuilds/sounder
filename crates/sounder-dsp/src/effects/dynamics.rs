//! Dynamics: feed-forward soft-knee `Compressor` and the effect-block `Gate`.

use crate::Processor;
use crate::util::{db_to_gain, flush_denormal, one_pole_coef, sanitize};

/// `20 / ln(10)`: dB = DB_PER_NEPER · ln(gain).
pub(crate) const DB_PER_NEPER: f32 = 8.685_889;

/// Validated compressor parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompressorParams {
    /// Threshold, dBFS.
    pub threshold_db: f32,
    /// Ratio (≥ 1).
    pub ratio: f32,
    /// Attack time, ms.
    pub attack_ms: f32,
    /// Release time, ms.
    pub release_ms: f32,
    /// Knee width, dB (0 = hard knee).
    pub knee_db: f32,
    /// Makeup gain, dB.
    pub makeup_db: f32,
}

/// Feed-forward compressor (Giannoulis/Massberg/Reiss topology): instantaneous level in dB →
/// soft-knee static curve → attack/release smoothing of the gain reduction → makeup.
pub struct Compressor {
    p: CompressorParams,
    slope: f32,
    attack: f32,
    release: f32,
    /// Smoothed gain change, dB (≤ 0).
    gr_db: f32,
    makeup: f32,
}

impl Compressor {
    /// Build from validated parameters.
    pub fn new(sample_rate: u32, p: CompressorParams) -> Self {
        Self {
            p,
            slope: 1.0 / p.ratio.max(1.0) - 1.0,
            attack: one_pole_coef(p.attack_ms.max(0.05), sample_rate),
            release: one_pole_coef(p.release_ms.max(1.0), sample_rate),
            gr_db: 0.0,
            makeup: db_to_gain(p.makeup_db),
        }
    }

    /// Static gain change (dB, ≤ 0) for an input level in dB.
    #[inline]
    pub fn static_gain_db(&self, level_db: f32) -> f32 {
        let over = level_db - self.p.threshold_db;
        let w = self.p.knee_db;
        if w > 0.0 && 2.0 * over.abs() <= w {
            let t = over + 0.5 * w;
            self.slope * t * t / (2.0 * w)
        } else if over > 0.0 {
            self.slope * over
        } else {
            0.0
        }
    }

    /// Current gain reduction, dB (≥ 0).
    pub fn reduction_db(&self) -> f32 {
        -self.gr_db
    }
}

impl Processor for Compressor {
    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let v = sanitize(*x);
            let a = v.abs();
            let level_db = if a > 1e-6 { DB_PER_NEPER * a.ln() } else { -120.0 };
            let target = self.static_gain_db(level_db);
            let coef = if target < self.gr_db { self.attack } else { self.release };
            self.gr_db = flush_denormal(target + coef * (self.gr_db - target));
            let g = (self.gr_db / DB_PER_NEPER).exp() * self.makeup;
            *x = sanitize(v * g);
        }
    }

    fn reset(&mut self) {
        self.gr_db = 0.0;
    }
}

/// Validated gate parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateParams {
    /// Open threshold, dBFS (closes 3 dB lower).
    pub threshold_db: f32,
    /// Opening ramp time, ms.
    pub attack_ms: f32,
    /// Time the gate stays open after the level drops, ms.
    pub hold_ms: f32,
    /// Closing ramp time, ms.
    pub release_ms: f32,
    /// Attenuation when closed; the magnitude is used (`-40` and `40` both mean −40 dB).
    pub range_db: f32,
}

/// Noise gate with attack / hold / release and a finite range (floor).
pub struct GateFx {
    open_level: f32,
    close_level: f32,
    floor: f32,
    hold_samples: u32,
    hold_left: u32,
    env: f32,
    env_release: f32,
    gain: f32,
    attack_step: f32,
    release_step: f32,
    open: bool,
}

impl GateFx {
    /// Build from validated parameters.
    pub fn new(sample_rate: u32, p: GateParams) -> Self {
        let sr = sample_rate as f32;
        let floor = db_to_gain(-p.range_db.abs());
        let span = 1.0 - floor;
        Self {
            open_level: db_to_gain(p.threshold_db),
            close_level: db_to_gain(p.threshold_db - 3.0),
            floor,
            hold_samples: (p.hold_ms.max(0.0) * 0.001 * sr) as u32,
            hold_left: 0,
            env: 0.0,
            // Peak detector: instant attack, 10 ms release.
            env_release: one_pole_coef(10.0, sample_rate),
            gain: floor,
            attack_step: span / (p.attack_ms.max(0.1) * 0.001 * sr).max(1.0),
            release_step: span / (p.release_ms.max(1.0) * 0.001 * sr).max(1.0),
            open: false,
        }
    }

    /// Whether the gate is currently open (or holding).
    pub fn is_open(&self) -> bool {
        self.open
    }
}

impl Processor for GateFx {
    fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let v = sanitize(*x);
            let a = v.abs();
            self.env = flush_denormal(if a > self.env { a } else { a + self.env_release * (self.env - a) });
            if self.env >= self.open_level {
                self.open = true;
                self.hold_left = self.hold_samples;
            } else if self.open && self.env < self.close_level {
                if self.hold_left > 0 {
                    self.hold_left -= 1;
                } else {
                    self.open = false;
                }
            }
            if self.open {
                self.gain = (self.gain + self.attack_step).min(1.0);
            } else {
                self.gain = (self.gain - self.release_step).max(self.floor);
            }
            *x = sanitize(v * self.gain);
        }
    }

    fn reset(&mut self) {
        self.env = 0.0;
        self.gain = self.floor;
        self.hold_left = 0;
        self.open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comp(threshold_db: f32, ratio: f32, knee_db: f32) -> Compressor {
        Compressor::new(
            48_000,
            CompressorParams { threshold_db, ratio, attack_ms: 1.0, release_ms: 50.0, knee_db, makeup_db: 0.0 },
        )
    }

    #[test]
    fn static_curve() {
        let c = comp(-20.0, 4.0, 0.0);
        assert_eq!(c.static_gain_db(-30.0), 0.0);
        assert!((c.static_gain_db(-10.0) + 7.5).abs() < 1e-4);
        let soft = comp(-20.0, 4.0, 10.0);
        // Continuous at the knee edges and below the hard-knee curve inside the knee.
        assert!(soft.static_gain_db(-25.0).abs() < 1e-4);
        assert!((soft.static_gain_db(-15.0) - c.static_gain_db(-15.0)).abs() < 1e-3);
        assert!(soft.static_gain_db(-20.0) < 0.0);
    }

    #[test]
    fn compresses_loud_sine_steady_state() {
        let mut c = comp(-20.0, 4.0, 0.0);
        let mut b: Vec<f32> = (0..48_000).map(|n| 0.5 * (n as f32 * 0.05).sin()).collect();
        c.process(&mut b);
        let peak = b[40_000..].iter().fold(0f32, |m, x| m.max(x.abs()));
        // Input peak −6 dB → above threshold by 14 dB → output ≈ −20 + 3.5 = −16.5 dB peak
        // (instantaneous detector with release smoothing lands between the two).
        let peak_db = 20.0 * peak.log10();
        assert!(peak_db < -9.0 && peak_db > -18.0, "{peak_db}");
        assert!(c.reduction_db() > 0.0);
    }

    #[test]
    fn gate_opens_holds_and_closes_to_floor() {
        let p = GateParams { threshold_db: -30.0, attack_ms: 1.0, hold_ms: 20.0, release_ms: 10.0, range_db: -40.0 };
        let mut g = GateFx::new(48_000, p);
        let mut quiet = vec![0.001f32; 4800];
        g.process(&mut quiet);
        assert!(!g.is_open());
        assert!((quiet[4799] - 0.001 * db_to_gain(-40.0)).abs() < 1e-6);
        let mut loud = vec![0.5f32; 4800];
        g.process(&mut loud);
        assert!(g.is_open());
        assert!((loud[4799] - 0.5).abs() < 1e-6);
        let mut after = vec![0.0f32; 480];
        g.process(&mut after);
        assert!(g.is_open(), "hold keeps it open for 20 ms");
        let mut tail = vec![0.001f32; 9600];
        g.process(&mut tail);
        assert!(!g.is_open());
        assert!(tail[9599] < 0.001 * 0.02);
    }
}
