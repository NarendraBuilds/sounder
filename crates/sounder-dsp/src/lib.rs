//! Sounder DSP: everything that touches samples but not devices.
//!
//! All processing is **mono f32 at 48 kHz** ([`sounder_model::ENGINE_SAMPLE_RATE`]) unless a function
//! says otherwise. Real-time types ([`Processor`] implementors, [`VoiceChain`], [`Limiter`],
//! [`NoiseSuppressor`], [`MicGate`]) allocate only in their constructors: `process` must never
//! allocate, lock, block or panic (NaN/Inf input must be sanitized, not propagated).
//!
//! Module map:
//! * [`chain`] — builds a real-time [`VoiceChain`] from a [`sounder_model::ChainSpec`].
//! * [`effects`] — the individual effect blocks (pitch/formant vocoder, filters, dynamics, modulation, …).
//! * [`limiter`] — the always-on lookahead output limiter.
//! * [`noise`] — RNNoise-based noise suppression (nnnoiseless).
//! * [`gate`] — mic gate (Sounder PTT / always open / voice activity) with click-free ramps.
//! * [`analysis`] — loudness (EBU R128), peaks, silence detection, resampling, waveform peaks.
//! * [`render`] — offline rendering of a clip with its non-destructive settings.
//! * [`presets`] — built-in voice presets.
//! * [`starter`] — procedurally generated CC0 starter sound pack.

pub mod analysis;
pub mod chain;
pub mod effects;
pub mod gate;
pub mod limiter;
pub mod noise;
pub mod presets;
pub mod render;
pub mod starter;
pub mod util;

pub use chain::VoiceChain;
pub use gate::MicGate;
pub use limiter::Limiter;
pub use noise::NoiseSuppressor;

/// Errors from building DSP objects (processing itself never fails).
#[derive(Debug, thiserror::Error)]
pub enum DspError {
    /// A parameter is non-finite or outside its documented range; the message names the effect,
    /// the parameter, the value and the accepted range.
    #[error("invalid effect parameter: {0}")]
    InvalidParam(String),
    /// A configuration this crate cannot handle (e.g. a zero sample rate).
    #[error("unsupported: {0}")]
    Unsupported(String),
}

/// A real-time block processor operating in place on mono samples.
pub trait Processor: Send {
    /// Process `buf` in place. `buf.len()` is at most the `max_block` given at construction.
    fn process(&mut self, buf: &mut [f32]);
    /// Clear internal state (delay lines, envelopes) without reallocating.
    fn reset(&mut self);
    /// Algorithmic latency this processor adds, in samples.
    fn latency_samples(&self) -> usize {
        0
    }
}
