//! `PitchShift` and `FormantShift` processors (thin wrappers around [`StftShifter`]).

use super::stft::{StftShifter, realtime_fft_size};
use crate::Processor;

/// Convert semitones to a frequency ratio.
#[inline]
pub fn semitones_to_ratio(semitones: f32) -> f32 {
    2f32.powf(semitones / 12.0)
}

/// Convert a formant shift in percent to the envelope warp factor (`+15` → 1.15).
#[inline]
pub fn percent_to_warp(percent: f32) -> f32 {
    1.0 + percent / 100.0
}

/// Duration-preserving pitch shift with optional formant preservation/shift.
/// Latency: `fft_size − 1` samples (1023 at 48 kHz, 21.3 ms).
pub struct PitchShiftFx {
    shifter: StftShifter,
}

impl PitchShiftFx {
    /// `formant_percent = None`: formants move with the pitch. `Some(p)`: the spectral envelope
    /// is preserved and shifted by `p` percent.
    pub fn new(sample_rate: u32, semitones: f32, formant_percent: Option<f32>) -> Self {
        let mut shifter = StftShifter::new(realtime_fft_size(sample_rate), sample_rate);
        shifter.set_ratio(semitones_to_ratio(semitones));
        shifter.set_formant(formant_percent.map(percent_to_warp));
        Self { shifter }
    }

    /// Formant shift only (pitch unchanged) by `percent`.
    pub fn formant_only(sample_rate: u32, percent: f32) -> Self {
        Self::new(sample_rate, 0.0, Some(percent))
    }
}

impl Processor for PitchShiftFx {
    fn process(&mut self, buf: &mut [f32]) {
        self.shifter.process(buf);
    }

    fn reset(&mut self) {
        self.shifter.reset();
    }

    fn latency_samples(&self) -> usize {
        self.shifter.latency()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions() {
        assert!((semitones_to_ratio(12.0) - 2.0).abs() < 1e-6);
        assert!((semitones_to_ratio(-12.0) - 0.5).abs() < 1e-6);
        assert!((percent_to_warp(15.0) - 1.15).abs() < 1e-6);
    }

    #[test]
    fn latency_is_reported() {
        assert_eq!(PitchShiftFx::new(48_000, 5.0, None).latency_samples(), 1023);
        assert_eq!(PitchShiftFx::formant_only(48_000, 10.0).latency_samples(), 1023);
    }
}
