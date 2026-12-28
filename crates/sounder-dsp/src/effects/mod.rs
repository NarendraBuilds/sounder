//! Effect blocks. Each maps to one [`sounder_model::EffectSpec`] variant; [`build_effect`] is the
//! single entry point used by [`crate::chain`].
//!
//! Submodules:
//! * [`biquad`] — RBJ cookbook biquads, `Filter` and `Eq`.
//! * [`basic`] — `Gain`, `Tremolo`, `RingMod`, `Bitcrush`.
//! * [`dynamics`] — feed-forward `Compressor` and the effect `Gate`.
//! * [`distortion`] — 2× oversampled waveshaper (`Distortion`).
//! * [`modulation`] — `Chorus`, `Flanger`.
//! * [`delay`] — feedback `Delay` with a lowpass in the loop.
//! * [`reverb`] — Freeverb-style `Reverb` tuned for 48 kHz.
//! * [`stft`] — the STFT phase-vocoder pitch shifter with cepstral formant preservation.
//! * [`pitch`] — `PitchShift` / `FormantShift` processors built on [`stft`].
//! * [`autotune`] — YIN pitch detection + scale snapping resynthesized through [`stft`].
//! * [`vocoder`] — channel vocoder with saw/square/noise carriers.
//! * [`subharmonic`] — octave-down synthesizer (`SubHarmonic`).
//! * [`oversample`] — half-band FIR used for 2× oversampling.
//!
//! Parameter policy: non-finite values and values outside the documented ranges below are
//! rejected with [`DspError::InvalidParam`]; values that depend on the sample rate (frequencies
//! above Nyquist) are clamped. Every processor sanitizes its input and output (NaN/Inf → 0,
//! bounded to ±8) and flushes denormals in its recursive state.
//!
//! | Effect | Accepted ranges |
//! |---|---|
//! | `Gain` | `db` −60..=24 |
//! | `PitchShift` | `semitones` −24..=24, `formant_percent` −50..=100 |
//! | `FormantShift` | `percent` −50..=100 |
//! | `Filter` / `Eq` band | `hz` 10..=24000 (clamped to 0.49·fs), `q` 0.05..=40, `gain_db` −48..=48; `Eq` ≤ 8 bands |
//! | `Compressor` | `threshold_db` −90..=0, `ratio` 1..=100, `attack_ms` 0..=1000, `release_ms` 0..=5000, `knee_db` 0..=48, `makeup_db` −24..=48 |
//! | `Gate` | `threshold_db` −120..=0, `attack_ms` 0..=1000, `hold_ms` 0..=5000, `release_ms` 0..=5000, `range_db` −120..=120 (magnitude = attenuation) |
//! | `Distortion` | `drive_db` −24..=60, `tone_hz` 20..=24000, `mix` 0..=1 |
//! | `Bitcrush` | `bits` 1..=32, `downsample` 0..=256 (0/1 = off), `mix` 0..=1 |
//! | `Chorus` | `rate_hz` 0..=20, `depth_ms` 0..=50, `delay_ms` 0..=100, `voices` 1..=8, `mix` 0..=1 |
//! | `Flanger` | `rate_hz` 0..=20, `depth_ms` 0..=20, `delay_ms` 0..=20, `feedback` −0.99..=0.99, `mix` 0..=1 |
//! | `Delay` | `time_ms` 1..=2000, `feedback` −0.99..=0.99, `lowpass_hz` 20..=24000, `mix` 0..=1 |
//! | `Reverb` | `room_size`, `damping` 0..=1, `predelay_ms` 0..=500, `mix` 0..=1 |
//! | `RingMod` | `freq_hz` 0..=20000, `mix` 0..=1 |
//! | `Vocoder` | `carrier_hz` 20..=2000, `bands` 4..=32, `mix` 0..=1 |
//! | `AutoTune` | `key` 0..=11, `speed` 0..=1, `mix` 0..=1 |
//! | `SubHarmonic` | `amount` 0..=2, `cutoff_hz` 30..=1000 |
//! | `Tremolo` | `rate_hz` 0..=40, `depth` 0..=1 |
//!
//! Wet/dry `mix` parameters are linear crossfades: `out = (1 - mix)·dry + mix·wet`.

pub mod autotune;
pub mod basic;
pub mod biquad;
pub mod delay;
pub mod distortion;
pub mod dynamics;
pub mod modulation;
pub mod oversample;
pub mod pitch;
pub mod reverb;
pub mod stft;
pub mod subharmonic;
pub mod vocoder;

use sounder_model::EffectSpec;

use crate::{DspError, Processor};

/// Maximum number of bands accepted by `EffectSpec::Eq`.
pub const MAX_EQ_BANDS: usize = 8;

/// Build the real-time processor for one effect block. Allocates; call off the audio thread.
///
/// `max_block` is the largest buffer that will be passed to [`Processor::process`]; effects
/// work sample-by-sample, so longer buffers are handled too. Fails with
/// [`DspError::InvalidParam`] for non-finite or out-of-range parameters (see the module docs),
/// and with [`DspError::Unsupported`] for a zero sample rate.
pub fn build_effect(spec: &EffectSpec, sample_rate: u32, max_block: usize) -> Result<Box<dyn Processor>, DspError> {
    if sample_rate == 0 {
        return Err(DspError::Unsupported("sample rate 0".into()));
    }
    // Every effect processes sample-by-sample (no block-sized scratch), so any buffer length is
    // fine; `max_block` is part of the constructor contract shared with the chain.
    let _ = max_block;
    let sr = sample_rate;
    let fx: Box<dyn Processor> = match spec {
        EffectSpec::Gain { db } => Box::new(basic::GainFx::new(check("gain", "db", *db, -60.0, 24.0)?)),
        EffectSpec::PitchShift { semitones, formant_percent } => {
            let st = check("pitchShift", "semitones", *semitones, -24.0, 24.0)?;
            let formant = match formant_percent {
                Some(p) => Some(check("pitchShift", "formantPercent", *p, -50.0, 100.0)?),
                None => None,
            };
            Box::new(pitch::PitchShiftFx::new(sr, st, formant))
        }
        EffectSpec::FormantShift { percent } => {
            Box::new(pitch::PitchShiftFx::formant_only(sr, check("formantShift", "percent", *percent, -50.0, 100.0)?))
        }
        EffectSpec::Filter { kind, hz, q, gain_db } => {
            let band = biquad::BandParams::validated("filter", *kind, *hz, *q, *gain_db)?;
            Box::new(biquad::FilterFx::new(sr, &[band]))
        }
        EffectSpec::Eq { bands } => {
            if bands.len() > MAX_EQ_BANDS {
                return Err(DspError::InvalidParam(format!(
                    "eq: {} bands given, at most {MAX_EQ_BANDS} are supported",
                    bands.len()
                )));
            }
            let parsed = bands
                .iter()
                .map(|b| biquad::BandParams::validated("eq", b.kind, b.hz, b.q, b.gain_db))
                .collect::<Result<Vec<_>, _>>()?;
            Box::new(biquad::FilterFx::new(sr, &parsed))
        }
        EffectSpec::Compressor { threshold_db, ratio, attack_ms, release_ms, knee_db, makeup_db } => {
            Box::new(dynamics::Compressor::new(
                sr,
                dynamics::CompressorParams {
                    threshold_db: check("compressor", "thresholdDb", *threshold_db, -90.0, 0.0)?,
                    ratio: check("compressor", "ratio", *ratio, 1.0, 100.0)?,
                    attack_ms: check("compressor", "attackMs", *attack_ms, 0.0, 1000.0)?,
                    release_ms: check("compressor", "releaseMs", *release_ms, 0.0, 5000.0)?,
                    knee_db: check("compressor", "kneeDb", *knee_db, 0.0, 48.0)?,
                    makeup_db: check("compressor", "makeupDb", *makeup_db, -24.0, 48.0)?,
                },
            ))
        }
        EffectSpec::Gate { threshold_db, attack_ms, hold_ms, release_ms, range_db } => Box::new(dynamics::GateFx::new(
            sr,
            dynamics::GateParams {
                threshold_db: check("gate", "thresholdDb", *threshold_db, -120.0, 0.0)?,
                attack_ms: check("gate", "attackMs", *attack_ms, 0.0, 1000.0)?,
                hold_ms: check("gate", "holdMs", *hold_ms, 0.0, 5000.0)?,
                release_ms: check("gate", "releaseMs", *release_ms, 0.0, 5000.0)?,
                range_db: check("gate", "rangeDb", *range_db, -120.0, 120.0)?,
            },
        )),
        EffectSpec::Distortion { kind, drive_db, tone_hz, mix } => Box::new(distortion::Distortion::new(
            sr,
            *kind,
            check("distortion", "driveDb", *drive_db, -24.0, 60.0)?,
            check("distortion", "toneHz", *tone_hz, 20.0, 24_000.0)?,
            check_mix("distortion", *mix)?,
        )),
        EffectSpec::Bitcrush { bits, downsample, mix } => {
            if *downsample > 256 {
                return Err(DspError::InvalidParam(format!("bitcrush: downsample {downsample} outside 0..=256")));
            }
            Box::new(basic::Bitcrush::new(
                check("bitcrush", "bits", *bits, 1.0, 32.0)?,
                (*downsample).max(1),
                check_mix("bitcrush", *mix)?,
            ))
        }
        EffectSpec::Chorus { rate_hz, depth_ms, delay_ms, voices, mix } => {
            if !(1..=8).contains(voices) {
                return Err(DspError::InvalidParam(format!("chorus: voices {voices} outside 1..=8")));
            }
            Box::new(modulation::Chorus::new(
                sr,
                check("chorus", "rateHz", *rate_hz, 0.0, 20.0)?,
                check("chorus", "depthMs", *depth_ms, 0.0, 50.0)?,
                check("chorus", "delayMs", *delay_ms, 0.0, 100.0)?,
                *voices as usize,
                check_mix("chorus", *mix)?,
            ))
        }
        EffectSpec::Flanger { rate_hz, depth_ms, delay_ms, feedback, mix } => Box::new(modulation::Flanger::new(
            sr,
            check("flanger", "rateHz", *rate_hz, 0.0, 20.0)?,
            check("flanger", "depthMs", *depth_ms, 0.0, 20.0)?,
            check("flanger", "delayMs", *delay_ms, 0.0, 20.0)?,
            check("flanger", "feedback", *feedback, -0.99, 0.99)?,
            check_mix("flanger", *mix)?,
        )),
        EffectSpec::Delay { time_ms, feedback, lowpass_hz, mix } => Box::new(delay::DelayFx::new(
            sr,
            check("delay", "timeMs", *time_ms, 1.0, 2000.0)?,
            check("delay", "feedback", *feedback, -0.99, 0.99)?,
            check("delay", "lowpassHz", *lowpass_hz, 20.0, 24_000.0)?,
            check_mix("delay", *mix)?,
        )),
        EffectSpec::Reverb { room_size, damping, predelay_ms, mix } => Box::new(reverb::Reverb::new(
            sr,
            check("reverb", "roomSize", *room_size, 0.0, 1.0)?,
            check("reverb", "damping", *damping, 0.0, 1.0)?,
            check("reverb", "predelayMs", *predelay_ms, 0.0, 500.0)?,
            check_mix("reverb", *mix)?,
        )),
        EffectSpec::RingMod { freq_hz, mix } => Box::new(basic::RingMod::new(
            sr,
            check("ringMod", "freqHz", *freq_hz, 0.0, 20_000.0)?,
            check_mix("ringMod", *mix)?,
        )),
        EffectSpec::Vocoder { carrier, carrier_hz, bands, mix } => {
            if !(vocoder::MIN_BANDS..=vocoder::MAX_BANDS).contains(&(*bands as usize)) {
                return Err(DspError::InvalidParam(format!(
                    "vocoder: bands {bands} outside {}..={}",
                    vocoder::MIN_BANDS,
                    vocoder::MAX_BANDS
                )));
            }
            Box::new(vocoder::Vocoder::new(
                sr,
                *carrier,
                check("vocoder", "carrierHz", *carrier_hz, 20.0, 2000.0)?,
                *bands as usize,
                check_mix("vocoder", *mix)?,
            ))
        }
        EffectSpec::AutoTune { key, scale, speed, mix } => {
            if *key > 11 {
                return Err(DspError::InvalidParam(format!("autoTune: key {key} outside 0..=11")));
            }
            Box::new(autotune::AutoTune::new(
                sr,
                *key,
                *scale,
                check("autoTune", "speed", *speed, 0.0, 1.0)?,
                check_mix("autoTune", *mix)?,
            ))
        }
        EffectSpec::SubHarmonic { amount, cutoff_hz } => Box::new(subharmonic::SubHarmonic::new(
            sr,
            check("subHarmonic", "amount", *amount, 0.0, 2.0)?,
            check("subHarmonic", "cutoffHz", *cutoff_hz, 30.0, 1000.0)?,
        )),
        EffectSpec::Tremolo { rate_hz, depth } => Box::new(basic::Tremolo::new(
            sr,
            check("tremolo", "rateHz", *rate_hz, 0.0, 40.0)?,
            check("tremolo", "depth", *depth, 0.0, 1.0)?,
        )),
    };
    Ok(fx)
}

/// Validate that `value` is finite and inside `[lo, hi]`.
pub(crate) fn check(effect: &str, param: &str, value: f32, lo: f32, hi: f32) -> Result<f32, DspError> {
    if !value.is_finite() {
        return Err(DspError::InvalidParam(format!("{effect}: {param} is not a finite number")));
    }
    if value < lo || value > hi {
        return Err(DspError::InvalidParam(format!("{effect}: {param} = {value} outside {lo}..={hi}")));
    }
    Ok(value)
}

/// Validate a 0..=1 wet/dry mix.
pub(crate) fn check_mix(effect: &str, mix: f32) -> Result<f32, DspError> {
    check(effect, "mix", mix, 0.0, 1.0)
}

/// Clamp a frequency into the usable range for `sample_rate` (10 Hz .. 0.49·fs).
#[inline]
pub(crate) fn clamp_hz(hz: f32, sample_rate: u32) -> f32 {
    hz.clamp(10.0, 0.49 * sample_rate as f32)
}

/// Linear wet/dry crossfade.
#[inline]
pub(crate) fn blend(dry: f32, wet: f32, mix: f32) -> f32 {
    dry + (wet - dry) * mix
}

#[cfg(test)]
mod tests;
