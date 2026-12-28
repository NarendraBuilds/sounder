//! Effect blocks. Each maps to one [`sounder_model::EffectSpec`] variant.
//!
//! STUB: the implementer splits this into submodules (e.g. `effects/pitch.rs` for the STFT phase
//! vocoder with cepstral-envelope formant preservation, `effects/biquad.rs`, `effects/reverb.rs`, …)
//! and exposes `pub fn build_effect(spec: &EffectSpec, sample_rate: u32, max_block: usize)
//! -> Result<Box<dyn Processor>, DspError>` for [`crate::chain`].
