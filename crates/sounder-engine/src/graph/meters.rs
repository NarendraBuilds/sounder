//! Lock-free meter publication from the audio thread (atomics holding `f32` bits).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use sounder_model::Meters;

/// Silence floor reported by every dB meter.
pub const METER_FLOOR_DB: f32 = -120.0;

#[derive(Debug)]
struct AtomicF32(AtomicU32);

impl AtomicF32 {
    fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    fn store(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed);
    }
    fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

/// Shared meter values. The audio thread writes once per block; any thread may read.
#[derive(Debug)]
pub struct MeterBank {
    mic_rms_db: AtomicF32,
    mic_peak_db: AtomicF32,
    output_peak_db: AtomicF32,
    limiter_reduction_db: AtomicF32,
    gate_open: AtomicBool,
    active_clips: AtomicU32,
    dsp_load: AtomicF32,
    latency_samples: AtomicU32,
}

impl Default for MeterBank {
    fn default() -> Self {
        Self {
            mic_rms_db: AtomicF32::new(METER_FLOOR_DB),
            mic_peak_db: AtomicF32::new(METER_FLOOR_DB),
            output_peak_db: AtomicF32::new(METER_FLOOR_DB),
            limiter_reduction_db: AtomicF32::new(0.0),
            gate_open: AtomicBool::new(false),
            active_clips: AtomicU32::new(0),
            dsp_load: AtomicF32::new(0.0),
            latency_samples: AtomicU32::new(0),
        }
    }
}

impl MeterBank {
    /// Publish a full set of values (audio thread).
    pub fn publish(&self, m: &Meters) {
        self.mic_rms_db.store(m.mic_rms_db);
        self.mic_peak_db.store(m.mic_peak_db);
        self.output_peak_db.store(m.output_peak_db);
        self.limiter_reduction_db.store(m.limiter_reduction_db);
        self.gate_open.store(m.gate_open, Ordering::Relaxed);
        self.active_clips.store(m.active_clips, Ordering::Relaxed);
        self.dsp_load.store(m.dsp_load);
    }

    /// Publish the current voice-path latency (audio thread).
    pub fn publish_latency(&self, samples: usize) {
        self.latency_samples.store(u32::try_from(samples).unwrap_or(u32::MAX), Ordering::Relaxed);
    }

    /// Latest voice-path latency (noise suppression + active chain + limiter), samples.
    pub fn latency_samples(&self) -> usize {
        self.latency_samples.load(Ordering::Relaxed) as usize
    }

    /// Latest values (any thread).
    pub fn snapshot(&self) -> Meters {
        Meters {
            mic_rms_db: self.mic_rms_db.load(),
            mic_peak_db: self.mic_peak_db.load(),
            output_peak_db: self.output_peak_db.load(),
            limiter_reduction_db: self.limiter_reduction_db.load(),
            gate_open: self.gate_open.load(Ordering::Relaxed),
            active_clips: self.active_clips.load(Ordering::Relaxed),
            dsp_load: self.dsp_load.load(),
        }
    }
}

/// Ballistics for one level meter: RMS with a ~100 ms window, peak with ~300 ms decay.
#[derive(Debug, Clone, Copy)]
pub struct LevelMeter {
    mean_square: f32,
    peak: f32,
}

impl Default for LevelMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl LevelMeter {
    /// RMS integration time constant, seconds.
    pub const RMS_TAU_S: f32 = 0.1;
    /// Peak fall-back time constant, seconds.
    pub const PEAK_TAU_S: f32 = 0.3;

    /// A silent meter.
    pub const fn new() -> Self {
        Self { mean_square: 0.0, peak: 0.0 }
    }

    /// Feed one block. Non-finite samples count as silence.
    pub fn update(&mut self, block: &[f32], sample_rate: u32) {
        if block.is_empty() {
            return;
        }
        let mut sum = 0.0f32;
        let mut peak = 0.0f32;
        for &x in block {
            let x = if x.is_finite() { x } else { 0.0 };
            sum += x * x;
            peak = peak.max(x.abs());
        }
        let n = block.len() as f32;
        let sr = sample_rate.max(1) as f32;
        let a = 1.0 - (-n / (Self::RMS_TAU_S * sr)).exp();
        self.mean_square += a * (sum / n - self.mean_square);
        let decay = (-n / (Self::PEAK_TAU_S * sr)).exp();
        self.peak = peak.max(self.peak * decay);
    }

    /// RMS level, dBFS (floored at [`METER_FLOOR_DB`]).
    pub fn rms_db(&self) -> f32 {
        to_db(self.mean_square.max(0.0).sqrt())
    }

    /// Decaying peak level, dBFS.
    pub fn peak_db(&self) -> f32 {
        to_db(self.peak)
    }
}

fn to_db(gain: f32) -> f32 {
    if gain <= 1e-6 { METER_FLOOR_DB } else { (20.0 * gain.log10()).max(METER_FLOOR_DB) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_levels() {
        let sr = 48_000;
        let block: Vec<f32> = (0..480).map(|i| 0.5 * (i as f32 * 2.0 * std::f32::consts::PI * 1000.0 / sr as f32).sin()).collect();
        let mut m = LevelMeter::new();
        for _ in 0..200 {
            m.update(&block, sr);
        }
        assert!((m.peak_db() - (-6.02)).abs() < 0.2, "peak {}", m.peak_db());
        assert!((m.rms_db() - (-9.03)).abs() < 0.3, "rms {}", m.rms_db());
    }

    #[test]
    fn decays_to_floor() {
        let mut m = LevelMeter::new();
        m.update(&[1.0; 480], 48_000);
        for _ in 0..2000 {
            m.update(&[0.0; 480], 48_000);
        }
        assert_eq!(m.peak_db(), METER_FLOOR_DB);
        assert_eq!(m.rms_db(), METER_FLOOR_DB);
    }

    #[test]
    fn bank_round_trip() {
        let bank = MeterBank::default();
        assert_eq!(bank.snapshot().mic_rms_db, METER_FLOOR_DB);
        let m = Meters { mic_rms_db: -20.0, gate_open: true, active_clips: 3, dsp_load: 0.25, ..Default::default() };
        bank.publish(&m);
        assert_eq!(bank.snapshot(), m);
    }
}
