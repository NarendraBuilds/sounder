//! Real-time voice effect chain built from a [`ChainSpec`].

use sounder_model::ChainSpec;

use crate::{DspError, Processor};

/// An ordered chain of effect processors plus dry/wet blend and output gain.
///
/// * Built off the audio thread with [`VoiceChain::build`] (allocates), then moved to the audio thread.
/// * The dry path is delayed by the chain latency before blending so wet < 1 does not comb-filter.
pub struct VoiceChain {
    stages: Vec<Box<dyn Processor>>,
    sample_rate: u32,
    max_block: usize,
    wet: f32,
    output_gain: f32,
}

impl VoiceChain {
    /// Build processors for every effect in `spec`. Fails on out-of-range parameters.
    pub fn build(spec: &ChainSpec, sample_rate: u32, max_block: usize) -> Result<Self, DspError> {
        // STUB: implementers replace with real effect construction (see `effects`).
        let _ = &spec.effects;
        Ok(Self {
            stages: Vec::new(),
            sample_rate,
            max_block,
            wet: spec.wet.clamp(0.0, 1.0),
            output_gain: crate::util::db_to_gain(spec.output_gain_db),
        })
    }

    /// A chain that passes audio through unchanged.
    pub fn passthrough(sample_rate: u32, max_block: usize) -> Self {
        Self { stages: Vec::new(), sample_rate, max_block, wet: 1.0, output_gain: 1.0 }
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        for s in &mut self.stages {
            s.process(buf);
        }
        for x in buf.iter_mut() {
            *x *= self.output_gain;
        }
        let _ = self.wet;
    }

    pub fn reset(&mut self) {
        for s in &mut self.stages {
            s.reset();
        }
    }

    pub fn latency_samples(&self) -> usize {
        self.stages.iter().map(|s| s.latency_samples()).sum()
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn max_block(&self) -> usize {
        self.max_block
    }
}
