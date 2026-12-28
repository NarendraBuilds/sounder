//! Cross-effect tests: every `EffectSpec` variant is built through [`build_effect`] and driven
//! with noise, silence and impulses; validation; latency reporting; pitch accuracy; formants.

use std::f32::consts::TAU;

use sounder_model::{CarrierKind, DistortionKind, EffectSpec, EqBand, FilterKind, Scale};

use super::*;
use crate::util::Rng;

const SR: u32 = 48_000;
const BLOCK: usize = 480;

/// Exhaustive variant name (fails to compile when a variant is added without coverage here).
fn variant(spec: &EffectSpec) -> &'static str {
    match spec {
        EffectSpec::Gain { .. } => "gain",
        EffectSpec::PitchShift { .. } => "pitchShift",
        EffectSpec::FormantShift { .. } => "formantShift",
        EffectSpec::Filter { .. } => "filter",
        EffectSpec::Eq { .. } => "eq",
        EffectSpec::Compressor { .. } => "compressor",
        EffectSpec::Gate { .. } => "gate",
        EffectSpec::Distortion { .. } => "distortion",
        EffectSpec::Bitcrush { .. } => "bitcrush",
        EffectSpec::Chorus { .. } => "chorus",
        EffectSpec::Flanger { .. } => "flanger",
        EffectSpec::Delay { .. } => "delay",
        EffectSpec::Reverb { .. } => "reverb",
        EffectSpec::RingMod { .. } => "ringMod",
        EffectSpec::Vocoder { .. } => "vocoder",
        EffectSpec::AutoTune { .. } => "autoTune",
        EffectSpec::SubHarmonic { .. } => "subHarmonic",
        EffectSpec::Tremolo { .. } => "tremolo",
    }
}

const ALL_VARIANTS: [&str; 18] = [
    "gain",
    "pitchShift",
    "formantShift",
    "filter",
    "eq",
    "compressor",
    "gate",
    "distortion",
    "bitcrush",
    "chorus",
    "flanger",
    "delay",
    "reverb",
    "ringMod",
    "vocoder",
    "autoTune",
    "subHarmonic",
    "tremolo",
];

/// Typical and extreme settings for every variant.
pub(crate) fn sample_specs() -> Vec<EffectSpec> {
    let band = |kind, hz, q, gain_db| EqBand { kind, hz, q, gain_db };
    let mut v = vec![
        EffectSpec::Gain { db: -6.0 },
        EffectSpec::Gain { db: 24.0 },
        EffectSpec::PitchShift { semitones: 12.0, formant_percent: None },
        EffectSpec::PitchShift { semitones: -24.0, formant_percent: Some(0.0) },
        EffectSpec::PitchShift { semitones: 24.0, formant_percent: Some(100.0) },
        EffectSpec::PitchShift { semitones: 4.0, formant_percent: Some(-50.0) },
        EffectSpec::FormantShift { percent: 20.0 },
        EffectSpec::FormantShift { percent: -50.0 },
        EffectSpec::Eq {
            bands: vec![
                band(FilterKind::HighPass, 80.0, 0.707, 0.0),
                band(FilterKind::LowShelf, 200.0, 0.707, 12.0),
                band(FilterKind::Peak, 3000.0, 2.0, 48.0),
                band(FilterKind::Notch, 5000.0, 40.0, 0.0),
                band(FilterKind::BandPass, 1000.0, 0.05, 0.0),
                band(FilterKind::HighShelf, 8000.0, 0.707, -48.0),
                band(FilterKind::LowPass, 24_000.0, 0.707, 0.0),
                band(FilterKind::Peak, 10.0, 40.0, 48.0),
            ],
        },
        EffectSpec::Eq { bands: vec![] },
        EffectSpec::Compressor {
            threshold_db: -30.0,
            ratio: 4.0,
            attack_ms: 5.0,
            release_ms: 80.0,
            knee_db: 6.0,
            makeup_db: 6.0,
        },
        EffectSpec::Compressor {
            threshold_db: -90.0,
            ratio: 100.0,
            attack_ms: 0.0,
            release_ms: 0.0,
            knee_db: 48.0,
            makeup_db: 48.0,
        },
        EffectSpec::Gate { threshold_db: -50.0, attack_ms: 1.0, hold_ms: 50.0, release_ms: 100.0, range_db: -60.0 },
        EffectSpec::Gate { threshold_db: 0.0, attack_ms: 0.0, hold_ms: 0.0, release_ms: 0.0, range_db: 120.0 },
        EffectSpec::Bitcrush { bits: 4.0, downsample: 8, mix: 1.0 },
        EffectSpec::Bitcrush { bits: 1.0, downsample: 0, mix: 0.5 },
        EffectSpec::Bitcrush { bits: 32.0, downsample: 256, mix: 1.0 },
        EffectSpec::Chorus { rate_hz: 0.8, depth_ms: 3.0, delay_ms: 15.0, voices: 3, mix: 0.5 },
        EffectSpec::Chorus { rate_hz: 20.0, depth_ms: 50.0, delay_ms: 0.0, voices: 8, mix: 1.0 },
        EffectSpec::Flanger { rate_hz: 0.3, depth_ms: 2.0, delay_ms: 1.0, feedback: 0.7, mix: 0.5 },
        EffectSpec::Flanger { rate_hz: 20.0, depth_ms: 20.0, delay_ms: 20.0, feedback: -0.99, mix: 1.0 },
        EffectSpec::Delay { time_ms: 250.0, feedback: 0.5, lowpass_hz: 4000.0, mix: 0.4 },
        EffectSpec::Delay { time_ms: 1.0, feedback: 0.99, lowpass_hz: 24_000.0, mix: 1.0 },
        EffectSpec::Reverb { room_size: 0.6, damping: 0.5, predelay_ms: 20.0, mix: 0.3 },
        EffectSpec::Reverb { room_size: 1.0, damping: 0.0, predelay_ms: 500.0, mix: 1.0 },
        EffectSpec::RingMod { freq_hz: 30.0, mix: 0.7 },
        EffectSpec::RingMod { freq_hz: 20_000.0, mix: 1.0 },
        EffectSpec::Vocoder { carrier: CarrierKind::Saw, carrier_hz: 110.0, bands: 16, mix: 1.0 },
        EffectSpec::Vocoder { carrier: CarrierKind::Square, carrier_hz: 2000.0, bands: 32, mix: 0.5 },
        EffectSpec::Vocoder { carrier: CarrierKind::Noise, carrier_hz: 20.0, bands: 4, mix: 1.0 },
        EffectSpec::AutoTune { key: 0, scale: Scale::Major, speed: 1.0, mix: 1.0 },
        EffectSpec::AutoTune { key: 11, scale: Scale::PentatonicMinor, speed: 0.0, mix: 0.5 },
        EffectSpec::AutoTune { key: 5, scale: Scale::Chromatic, speed: 0.5, mix: 1.0 },
        EffectSpec::AutoTune { key: 9, scale: Scale::Minor, speed: 0.8, mix: 1.0 },
        EffectSpec::AutoTune { key: 2, scale: Scale::PentatonicMajor, speed: 0.3, mix: 1.0 },
        EffectSpec::SubHarmonic { amount: 0.8, cutoff_hz: 150.0 },
        EffectSpec::SubHarmonic { amount: 2.0, cutoff_hz: 1000.0 },
        EffectSpec::Tremolo { rate_hz: 5.0, depth: 0.5 },
        EffectSpec::Tremolo { rate_hz: 40.0, depth: 1.0 },
    ];
    for kind in [
        FilterKind::HighPass,
        FilterKind::LowPass,
        FilterKind::BandPass,
        FilterKind::Notch,
        FilterKind::Peak,
        FilterKind::LowShelf,
        FilterKind::HighShelf,
    ] {
        v.push(EffectSpec::Filter { kind, hz: 1000.0, q: 0.707, gain_db: 6.0 });
    }
    for kind in [DistortionKind::Soft, DistortionKind::Hard, DistortionKind::Fuzz] {
        v.push(EffectSpec::Distortion { kind, drive_db: 24.0, tone_hz: 5000.0, mix: 0.8 });
        v.push(EffectSpec::Distortion { kind, drive_db: 60.0, tone_hz: 24_000.0, mix: 1.0 });
    }
    v
}

fn run_blocks(fx: &mut dyn Processor, input: &[f32]) -> Vec<f32> {
    let mut out = input.to_vec();
    for chunk in out.chunks_mut(BLOCK) {
        fx.process(chunk);
    }
    out
}

fn white_noise(len: usize, amp: f32, seed: u64) -> Vec<f32> {
    let mut rng = Rng::new(seed);
    (0..len).map(|_| amp * rng.bipolar()).collect()
}

fn impulses(len: usize) -> Vec<f32> {
    (0..len).map(|n| if n % 12_000 == 0 { 1.0 } else { 0.0 }).collect()
}

fn sine(hz: f32, len: usize, amp: f32) -> Vec<f32> {
    (0..len).map(|n| amp * (TAU * hz * n as f32 / SR as f32).sin()).collect()
}

#[test]
fn sample_specs_cover_every_variant() {
    let specs = sample_specs();
    for name in ALL_VARIANTS {
        assert!(specs.iter().any(|s| variant(s) == name), "no sample spec for {name}");
    }
}

#[test]
fn every_variant_survives_noise_silence_and_impulses_for_5s() {
    let len = SR as usize * 5;
    let noise = white_noise(len, 1.0, 7);
    let silence = vec![0.0f32; len];
    let clicks = impulses(len);
    for spec in sample_specs() {
        let mut fx = build_effect(&spec, SR, BLOCK).unwrap_or_else(|e| panic!("{spec:?}: {e}"));
        for (label, input) in [("noise", &noise), ("silence", &silence), ("impulses", &clicks)] {
            fx.reset();
            let out = run_blocks(fx.as_mut(), input);
            assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 8.0), "{spec:?} on {label}: unbounded/NaN");
            if label == "silence" {
                let tail_peak = out[SR as usize..].iter().fold(0f32, |m, v| m.max(v.abs()));
                assert!(tail_peak < 1e-4, "{spec:?}: silence in, {tail_peak} out");
            }
        }
    }
}

#[test]
fn non_finite_input_is_sanitized() {
    let mut input = white_noise(SR as usize, 0.5, 3);
    for i in (0..input.len()).step_by(997) {
        input[i] = if i % 2 == 0 { f32::NAN } else { f32::INFINITY };
    }
    for spec in sample_specs() {
        let mut fx = build_effect(&spec, SR, BLOCK).unwrap();
        let out = run_blocks(fx.as_mut(), &input);
        assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 8.0), "{spec:?}");
    }
}

#[test]
fn odd_block_sizes_are_handled() {
    let input = white_noise(10_000, 0.5, 11);
    for spec in sample_specs() {
        let mut fx = build_effect(&spec, SR, BLOCK).unwrap();
        let mut out = input.clone();
        let mut pos = 0;
        for size in [1usize, 7, 480, 13, 1024, 64].iter().cycle() {
            if pos >= out.len() {
                break;
            }
            let end = (pos + size).min(out.len());
            fx.process(&mut out[pos..end]);
            pos = end;
        }
        assert!(out.iter().all(|v| v.is_finite()), "{spec:?}");
    }
}

#[test]
fn invalid_parameters_are_rejected() {
    let bad = [
        EffectSpec::Gain { db: f32::NAN },
        EffectSpec::Gain { db: 100.0 },
        EffectSpec::PitchShift { semitones: 30.0, formant_percent: None },
        EffectSpec::PitchShift { semitones: 0.0, formant_percent: Some(f32::INFINITY) },
        EffectSpec::FormantShift { percent: -80.0 },
        EffectSpec::Filter { kind: FilterKind::LowPass, hz: 0.0, q: 0.7, gain_db: 0.0 },
        EffectSpec::Filter { kind: FilterKind::LowPass, hz: 1000.0, q: 0.0, gain_db: 0.0 },
        EffectSpec::Eq { bands: vec![EqBand { kind: FilterKind::Peak, hz: 1000.0, q: 1.0, gain_db: 0.0 }; 9] },
        EffectSpec::Compressor {
            threshold_db: -20.0,
            ratio: 0.5,
            attack_ms: 1.0,
            release_ms: 50.0,
            knee_db: 0.0,
            makeup_db: 0.0,
        },
        EffectSpec::Gate { threshold_db: 10.0, attack_ms: 1.0, hold_ms: 1.0, release_ms: 1.0, range_db: -40.0 },
        EffectSpec::Distortion { kind: DistortionKind::Soft, drive_db: 10.0, tone_hz: 5000.0, mix: 1.5 },
        EffectSpec::Bitcrush { bits: 0.0, downsample: 1, mix: 1.0 },
        EffectSpec::Bitcrush { bits: 8.0, downsample: 1000, mix: 1.0 },
        EffectSpec::Chorus { rate_hz: 1.0, depth_ms: 1.0, delay_ms: 10.0, voices: 0, mix: 0.5 },
        EffectSpec::Chorus { rate_hz: 1.0, depth_ms: 1.0, delay_ms: 10.0, voices: 9, mix: 0.5 },
        EffectSpec::Flanger { rate_hz: 1.0, depth_ms: 1.0, delay_ms: 1.0, feedback: 1.0, mix: 0.5 },
        EffectSpec::Delay { time_ms: 0.0, feedback: 0.5, lowpass_hz: 5000.0, mix: 0.5 },
        EffectSpec::Reverb { room_size: 1.5, damping: 0.5, predelay_ms: 0.0, mix: 0.5 },
        EffectSpec::RingMod { freq_hz: -1.0, mix: 0.5 },
        EffectSpec::Vocoder { carrier: CarrierKind::Saw, carrier_hz: 100.0, bands: 2, mix: 1.0 },
        EffectSpec::Vocoder { carrier: CarrierKind::Saw, carrier_hz: 100.0, bands: 64, mix: 1.0 },
        EffectSpec::AutoTune { key: 12, scale: Scale::Major, speed: 0.5, mix: 1.0 },
        EffectSpec::AutoTune { key: 0, scale: Scale::Major, speed: -0.1, mix: 1.0 },
        EffectSpec::SubHarmonic { amount: 3.0, cutoff_hz: 100.0 },
        EffectSpec::Tremolo { rate_hz: 5.0, depth: f32::NAN },
    ];
    for spec in bad {
        match build_effect(&spec, SR, BLOCK) {
            Err(DspError::InvalidParam(msg)) => assert!(!msg.is_empty()),
            Err(e) => panic!("{spec:?}: wrong error {e}"),
            Ok(_) => panic!("{spec:?} accepted"),
        }
    }
    assert!(matches!(build_effect(&EffectSpec::Gain { db: 0.0 }, 0, BLOCK), Err(DspError::Unsupported(_))));
}

/// Index of the largest |sample|.
fn peak_index(x: &[f32]) -> usize {
    x.iter().enumerate().fold((0, 0f32), |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m }).0
}

#[test]
fn reported_latency_matches_measured_impulse_delay() {
    let cases = [
        EffectSpec::PitchShift { semitones: 0.0, formant_percent: None },
        EffectSpec::PitchShift { semitones: 0.0, formant_percent: Some(0.0) },
        EffectSpec::FormantShift { percent: 0.0 },
        EffectSpec::Distortion { kind: DistortionKind::Soft, drive_db: 0.0, tone_hz: 24_000.0, mix: 0.0 },
        EffectSpec::Distortion { kind: DistortionKind::Soft, drive_db: -24.0, tone_hz: 24_000.0, mix: 1.0 },
        EffectSpec::AutoTune { key: 0, scale: Scale::Chromatic, speed: 1.0, mix: 0.0 },
        EffectSpec::Gain { db: 0.0 },
        EffectSpec::Filter { kind: FilterKind::Peak, hz: 1000.0, q: 1.0, gain_db: 0.0 },
        EffectSpec::Compressor {
            threshold_db: 0.0,
            ratio: 1.0,
            attack_ms: 1.0,
            release_ms: 10.0,
            knee_db: 0.0,
            makeup_db: 0.0,
        },
    ];
    for spec in cases {
        let mut fx = build_effect(&spec, SR, BLOCK).unwrap();
        let mut input = vec![0.0f32; 4800];
        input[1000] = 0.5;
        let out = run_blocks(fx.as_mut(), &input);
        let measured = peak_index(&out) - 1000;
        assert_eq!(measured, fx.latency_samples(), "{spec:?}");
    }
}

fn zero_crossing_hz(x: &[f32]) -> f32 {
    let mut crossings = Vec::new();
    for i in 1..x.len() {
        if x[i - 1] < 0.0 && x[i] >= 0.0 {
            crossings.push((i - 1) as f32 + x[i - 1] / (x[i - 1] - x[i]));
        }
    }
    let span = crossings[crossings.len() - 1] - crossings[0];
    (crossings.len() - 1) as f32 * SR as f32 / span
}

#[test]
fn pitch_shift_octaves_on_220hz() {
    for (semitones, expect) in [(12.0f32, 440.0f32), (-12.0, 110.0)] {
        for formant_percent in [None, Some(0.0)] {
            let mut fx = build_effect(&EffectSpec::PitchShift { semitones, formant_percent }, SR, BLOCK).unwrap();
            let out = run_blocks(fx.as_mut(), &sine(220.0, SR as usize * 2, 0.5));
            let f = zero_crossing_hz(&out[SR as usize / 2..]);
            assert!((f - expect).abs() / expect < 0.03, "{semitones} st {formant_percent:?}: {f} Hz");
        }
    }
}

/// Spectral centroid (Hz) of `x` via a Hann-windowed FFT.
fn spectral_centroid(x: &[f32]) -> f32 {
    let n = x.len().next_power_of_two() / 2;
    let mut planner = realfft::RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n);
    let mut input: Vec<f32> =
        x[..n].iter().enumerate().map(|(i, v)| v * (0.5 - 0.5 * (TAU * i as f32 / n as f32).cos())).collect();
    let mut spec = fft.make_output_vec();
    fft.process(&mut input, &mut spec).unwrap();
    let (mut num, mut den) = (0.0f64, 0.0f64);
    for (k, c) in spec.iter().enumerate() {
        let p = c.norm_sqr() as f64;
        num += p * k as f64 * SR as f64 / n as f64;
        den += p;
    }
    (num / den.max(1e-30)) as f32
}

/// A vowel-like test signal: 150 Hz pulse train through two formant resonators.
fn vowel(len: usize) -> Vec<f32> {
    let mut f1 = biquad::Biquad::design(FilterKind::BandPass, SR, 700.0, 4.0, 0.0);
    let mut f2 = biquad::Biquad::design(FilterKind::BandPass, SR, 1200.0, 5.0, 0.0);
    let period = SR as f32 / 150.0;
    let mut phase = 0.0f32;
    (0..len)
        .map(|_| {
            phase += 1.0;
            let pulse = if phase >= period {
                phase -= period;
                1.0
            } else {
                0.0
            };
            2.0 * (f1.tick(pulse) + 0.6 * f2.tick(pulse))
        })
        .collect()
}

#[test]
fn formant_preservation_changes_spectral_centroid() {
    let input = vowel(SR as usize * 2);
    let base = spectral_centroid(&input[SR as usize / 2..]);
    let mut plain = build_effect(&EffectSpec::PitchShift { semitones: 12.0, formant_percent: None }, SR, BLOCK).unwrap();
    let mut keep = build_effect(&EffectSpec::PitchShift { semitones: 12.0, formant_percent: Some(0.0) }, SR, BLOCK).unwrap();
    let c_plain = spectral_centroid(&run_blocks(plain.as_mut(), &input)[SR as usize / 2..]);
    let c_keep = spectral_centroid(&run_blocks(keep.as_mut(), &input)[SR as usize / 2..]);
    // Plain shift moves the formants up an octave; preservation keeps them near the original.
    assert!(c_plain > c_keep * 1.3, "plain {c_plain} vs preserved {c_keep} (input {base})");
    assert!((c_keep / base - 1.0).abs() < 0.35, "preserved {c_keep} vs input {base}");
    // Formant-only shift moves the centroid in the requested direction without touching pitch.
    let mut up = build_effect(&EffectSpec::FormantShift { percent: 30.0 }, SR, BLOCK).unwrap();
    let c_up = spectral_centroid(&run_blocks(up.as_mut(), &input)[SR as usize / 2..]);
    assert!(c_up > base * 1.1, "formant +30 %: {c_up} vs {base}");
}

#[test]
fn reset_clears_tails() {
    for spec in sample_specs() {
        let mut fx = build_effect(&spec, SR, BLOCK).unwrap();
        let _ = run_blocks(fx.as_mut(), &white_noise(SR as usize, 0.5, 5));
        fx.reset();
        let out = run_blocks(fx.as_mut(), &vec![0.0f32; 4800]);
        let peak = out.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak <= 1e-6, "{spec:?}: {peak} after reset");
    }
}
