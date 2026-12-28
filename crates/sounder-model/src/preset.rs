//! Voice presets: serializable descriptions of an effect chain (PRD §6.2).
//! `sounder-dsp` turns a [`ChainSpec`] into real-time processors.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::PresetId;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct Preset {
    pub id: PresetId,
    pub name: String,
    pub description: String,
    pub emoji: String,
    pub builtin: bool,
    /// True for presets that need an AI model (v1.1); not used by DSP presets.
    pub requires_gpu: bool,
    pub chain: ChainSpec,
}

/// An ordered effect chain applied to the (mono, 48 kHz) voice signal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct ChainSpec {
    pub effects: Vec<EffectSpec>,
    /// Final dry/wet blend of the whole chain, 0 = dry voice only, 1 = fully processed.
    pub wet: f32,
    /// Output gain after the chain, dB.
    pub output_gain_db: f32,
}

impl Default for ChainSpec {
    fn default() -> Self {
        Self { effects: Vec::new(), wet: 1.0, output_gain_db: 0.0 }
    }
}

/// One effect block. Parameters carry their natural units (Hz, ms, dB); `mix` values are 0..=1.
/// To bypass a block, remove it from the chain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "type")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum EffectSpec {
    #[serde(rename_all = "camelCase")]
    Gain { db: f32 },
    /// Pitch shift that preserves duration.
    /// `formant_percent = None`: formants move with pitch (helium/chipmunk).
    /// `Some(p)`: the spectral envelope is preserved and then shifted by `p` percent
    /// (e.g. +15 for a natural female voice, -10 for a deeper male voice).
    #[serde(rename_all = "camelCase")]
    PitchShift { semitones: f32, formant_percent: Option<f32> },
    /// Formant shift only (pitch unchanged), percent.
    #[serde(rename_all = "camelCase")]
    FormantShift { percent: f32 },
    #[serde(rename_all = "camelCase")]
    Filter { kind: FilterKind, hz: f32, q: f32, gain_db: f32 },
    /// Up to 8 bands.
    #[serde(rename_all = "camelCase")]
    Eq { bands: Vec<EqBand> },
    #[serde(rename_all = "camelCase")]
    Compressor { threshold_db: f32, ratio: f32, attack_ms: f32, release_ms: f32, knee_db: f32, makeup_db: f32 },
    #[serde(rename_all = "camelCase")]
    Gate { threshold_db: f32, attack_ms: f32, hold_ms: f32, release_ms: f32, range_db: f32 },
    #[serde(rename_all = "camelCase")]
    Distortion { kind: DistortionKind, drive_db: f32, tone_hz: f32, mix: f32 },
    #[serde(rename_all = "camelCase")]
    Bitcrush { bits: f32, downsample: u32, mix: f32 },
    #[serde(rename_all = "camelCase")]
    Chorus { rate_hz: f32, depth_ms: f32, delay_ms: f32, voices: u32, mix: f32 },
    #[serde(rename_all = "camelCase")]
    Flanger { rate_hz: f32, depth_ms: f32, delay_ms: f32, feedback: f32, mix: f32 },
    #[serde(rename_all = "camelCase")]
    Delay { time_ms: f32, feedback: f32, lowpass_hz: f32, mix: f32 },
    /// Algorithmic reverb (Freeverb-style). `room_size`/`damping` 0..=1.
    #[serde(rename_all = "camelCase")]
    Reverb { room_size: f32, damping: f32, predelay_ms: f32, mix: f32 },
    #[serde(rename_all = "camelCase")]
    RingMod { freq_hz: f32, mix: f32 },
    /// Channel vocoder: the voice modulates a synthetic carrier (robot).
    #[serde(rename_all = "camelCase")]
    Vocoder { carrier: CarrierKind, carrier_hz: f32, bands: u32, mix: f32 },
    /// Scale-snapped pitch correction. `key` 0 = C … 11 = B; `speed` 0 = slow/natural, 1 = hard snap.
    #[serde(rename_all = "camelCase")]
    AutoTune { key: u8, scale: Scale, speed: f32, mix: f32 },
    /// Synthesizes an octave-down sub-harmonic below `cutoff_hz` (bass/earthquake).
    #[serde(rename_all = "camelCase")]
    SubHarmonic { amount: f32, cutoff_hz: f32 },
    #[serde(rename_all = "camelCase")]
    Tremolo { rate_hz: f32, depth: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum FilterKind {
    HighPass,
    LowPass,
    BandPass,
    Notch,
    Peak,
    LowShelf,
    HighShelf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct EqBand {
    pub kind: FilterKind,
    pub hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum DistortionKind {
    Soft,
    Hard,
    Fuzz,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum CarrierKind {
    Saw,
    Square,
    Noise,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum Scale {
    Chromatic,
    Major,
    Minor,
    PentatonicMajor,
    PentatonicMinor,
}
