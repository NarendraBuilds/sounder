//! Real-time voice effect chain built from a [`ChainSpec`].

use sounder_model::ChainSpec;

use crate::effects::build_effect;
use crate::util::{DelayLine, db_to_gain, sanitize};
use crate::{DspError, Processor};

/// Accepted range of [`ChainSpec::output_gain_db`].
pub const OUTPUT_GAIN_RANGE_DB: (f32, f32) = (-60.0, 24.0);

/// An ordered chain of effect processors plus dry/wet blend and output gain.
///
/// * Built off the audio thread with [`VoiceChain::build`] (allocates), then moved to the audio thread.
/// * The dry path is delayed by the chain latency before blending so wet < 1 does not comb-filter.
/// * `process` handles any buffer length (internally in `max_block` chunks) without allocating.
pub struct VoiceChain {
    stages: Vec<Box<dyn Processor>>,
    sample_rate: u32,
    max_block: usize,
    wet: f32,
    output_gain: f32,
    latency: usize,
    dry_line: DelayLine,
    dry_scratch: Vec<f32>,
}

impl VoiceChain {
    /// Build processors for every effect in `spec`. Fails on out-of-range parameters
    /// ([`DspError::InvalidParam`]: see [`crate::effects`]; `wet` must be 0..=1 and
    /// `output_gain_db` −60..=24) and on a zero sample rate ([`DspError::Unsupported`]).
    pub fn build(spec: &ChainSpec, sample_rate: u32, max_block: usize) -> Result<Self, DspError> {
        if sample_rate == 0 {
            return Err(DspError::Unsupported("sample rate 0".into()));
        }
        let wet = crate::effects::check("chain", "wet", spec.wet, 0.0, 1.0)?;
        let (lo, hi) = OUTPUT_GAIN_RANGE_DB;
        let gain_db = crate::effects::check("chain", "outputGainDb", spec.output_gain_db, lo, hi)?;
        let max_block = max_block.max(1);
        let stages =
            spec.effects.iter().map(|e| build_effect(e, sample_rate, max_block)).collect::<Result<Vec<_>, _>>()?;
        let latency = stages.iter().map(|s| s.latency_samples()).sum();
        Ok(Self {
            stages,
            sample_rate,
            max_block,
            wet,
            output_gain: db_to_gain(gain_db),
            latency,
            dry_line: DelayLine::new(latency),
            dry_scratch: vec![0.0; max_block],
        })
    }

    /// A chain that passes audio through unchanged.
    pub fn passthrough(sample_rate: u32, max_block: usize) -> Self {
        let max_block = max_block.max(1);
        Self {
            stages: Vec::new(),
            sample_rate,
            max_block,
            wet: 1.0,
            output_gain: 1.0,
            latency: 0,
            dry_line: DelayLine::new(0),
            dry_scratch: vec![0.0; max_block],
        }
    }

    /// Process `buf` in place: effects in order, then the latency-aligned dry/wet blend, then the
    /// output gain. NaN/Inf never leave the chain.
    pub fn process(&mut self, buf: &mut [f32]) {
        for chunk in buf.chunks_mut(self.max_block) {
            let dry = &mut self.dry_scratch[..chunk.len()];
            for (d, x) in dry.iter_mut().zip(chunk.iter_mut()) {
                *x = sanitize(*x);
                *d = *x;
            }
            for s in &mut self.stages {
                s.process(chunk);
            }
            for (x, &d) in chunk.iter_mut().zip(dry.iter()) {
                self.dry_line.push(d);
                let aligned = self.dry_line.read(self.latency);
                let mixed = aligned + (sanitize(*x) - aligned) * self.wet;
                *x = sanitize(mixed * self.output_gain);
            }
        }
    }

    /// Clear every stage's state and the dry delay (no reallocation).
    pub fn reset(&mut self) {
        for s in &mut self.stages {
            s.reset();
        }
        self.dry_line.clear();
    }

    /// Total latency of the chain (sum of the stages'), samples. The dry path is delayed by the
    /// same amount, so this is also the latency of the blended output.
    pub fn latency_samples(&self) -> usize {
        self.latency
    }

    /// Change the dry/wet blend without rebuilding (clamped to 0..=1; NaN ignored).
    pub fn set_wet(&mut self, wet: f32) {
        if !wet.is_nan() {
            self.wet = wet.clamp(0.0, 1.0);
        }
    }

    /// Current dry/wet blend.
    pub fn wet(&self) -> f32 {
        self.wet
    }

    /// Change the output gain without rebuilding (clamped to −60..=24 dB; NaN ignored).
    pub fn set_output_gain_db(&mut self, db: f32) {
        if !db.is_nan() {
            self.output_gain = db_to_gain(db.clamp(OUTPUT_GAIN_RANGE_DB.0, OUTPUT_GAIN_RANGE_DB.1));
        }
    }

    /// Number of effect stages.
    pub fn len(&self) -> usize {
        self.stages.len()
    }

    /// True for a chain without effect stages.
    pub fn is_empty(&self) -> bool {
        self.stages.is_empty()
    }

    /// Sample rate the chain was built for.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Largest chunk handed to each stage.
    pub fn max_block(&self) -> usize {
        self.max_block
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sounder_model::{EffectSpec, FilterKind};

    fn impulse_response(chain: &mut VoiceChain, n: usize) -> Vec<f32> {
        let mut b = vec![0.0f32; n];
        b[0] = 1.0;
        for c in b.chunks_mut(480) {
            chain.process(c);
        }
        b
    }

    fn argmax(x: &[f32]) -> usize {
        x.iter().enumerate().fold((0, 0.0f32), |(bi, bv), (i, v)| if v.abs() > bv { (i, v.abs()) } else { (bi, bv) }).0
    }

    #[test]
    fn passthrough_is_identity() {
        let mut c = VoiceChain::passthrough(48_000, 480);
        let input: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.01).sin()).collect();
        let mut b = input.clone();
        c.process(&mut b);
        assert_eq!(b, input);
        assert_eq!(c.latency_samples(), 0);
        assert!(c.is_empty());
    }

    #[test]
    fn dry_path_is_latency_aligned() {
        // Pitch shift by 0 is a pure delay of the shifter latency; with wet = 0.5 both paths must
        // line up into a single impulse of height 1.
        let spec = ChainSpec {
            effects: vec![EffectSpec::PitchShift { semitones: 0.0, formant_percent: None }],
            wet: 0.5,
            output_gain_db: 0.0,
        };
        let mut c = VoiceChain::build(&spec, 48_000, 480).unwrap();
        let lat = c.latency_samples();
        assert!(lat > 0);
        let ir = impulse_response(&mut c, 4800);
        assert_eq!(argmax(&ir), lat);
        assert!((ir[lat] - 1.0).abs() < 1e-3, "{}", ir[lat]);
    }

    #[test]
    fn output_gain_and_wet_zero() {
        let spec = ChainSpec {
            effects: vec![EffectSpec::Filter { kind: FilterKind::LowPass, hz: 200.0, q: 0.7, gain_db: 0.0 }],
            wet: 0.0,
            output_gain_db: -6.0206,
        };
        let mut c = VoiceChain::build(&spec, 48_000, 64).unwrap();
        let mut b = vec![0.0f32; 300];
        b[0] = 1.0;
        c.process(&mut b);
        assert!((b[0] - 0.5).abs() < 1e-4);
        assert!(b[1..].iter().all(|v| v.abs() < 1e-6));
    }

    #[test]
    fn invalid_specs_are_rejected() {
        let bad_wet = ChainSpec { wet: 1.5, ..Default::default() };
        assert!(VoiceChain::build(&bad_wet, 48_000, 480).is_err());
        let bad_gain = ChainSpec { output_gain_db: f32::NAN, ..Default::default() };
        assert!(VoiceChain::build(&bad_gain, 48_000, 480).is_err());
        let bad_fx = ChainSpec { effects: vec![EffectSpec::Gain { db: 100.0 }], ..Default::default() };
        assert!(VoiceChain::build(&bad_fx, 48_000, 480).is_err());
        assert!(matches!(VoiceChain::build(&ChainSpec::default(), 0, 480), Err(DspError::Unsupported(_))));
    }

    #[test]
    fn larger_buffers_than_max_block_are_chunked() {
        let spec = ChainSpec { effects: vec![EffectSpec::Gain { db: 6.0206 }], ..Default::default() };
        let mut c = VoiceChain::build(&spec, 48_000, 16).unwrap();
        let mut b = vec![0.25f32; 1000];
        c.process(&mut b);
        assert!(b.iter().all(|v| (v - 0.5).abs() < 1e-4));
        c.set_wet(0.0);
        c.set_output_gain_db(0.0);
        let mut b = vec![0.25f32; 10];
        c.process(&mut b);
        assert!(b.iter().all(|v| (v - 0.25).abs() < 1e-6));
    }
}
