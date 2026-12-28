//! Every built-in preset: robustness, latency, level calibration, swap and reset.

mod common;

use common::*;
use sounder_dsp::VoiceChain;
use sounder_dsp::analysis::measure_loudness;
use sounder_dsp::presets::{BUILTIN_PRESET_IDS, builtin_presets};

fn build(id: &str) -> VoiceChain {
    let p = sounder_dsp::presets::builtin_preset(id).expect("preset exists");
    VoiceChain::build(&p.chain, SR, BLOCK).unwrap_or_else(|e| panic!("{id}: {e}"))
}

#[test]
fn every_preset_survives_noise_silence_and_impulses_for_5s() {
    let len = SR as usize * 5;
    let inputs = [
        ("noise", noise(len, 1.0, 11)),
        ("+20 dB noise", noise(len, 10.0, 12)),
        ("silence", vec![0.0; len]),
        ("impulses", impulses(len, 1.0)),
        ("+20 dB speech", speechlike(len, 10.0)),
    ];
    for p in builtin_presets() {
        let mut chain = build(&p.id);
        for (label, input) in &inputs {
            chain.reset();
            let out = run_blocks(input, |b| chain.process(b));
            assert!(out.iter().all(|v| v.is_finite()), "{}: NaN/Inf on {label}", p.id);
            // Effects bound their output (±8); the chain's output gain is at most a few dB.
            assert!(peak(&out) <= 8.0 * 2.0, "{}: unbounded on {label}: {}", p.id, peak(&out));
            if *label == "silence" {
                assert!(peak(&out) < 1e-4, "{}: silence in, {} out", p.id, peak(&out));
            }
        }
    }
}

#[test]
fn every_preset_latency_is_within_budget() {
    for p in builtin_presets() {
        let chain = build(&p.id);
        let lat = chain.latency_samples();
        let ms = lat as f32 * 1000.0 / SR as f32;
        eprintln!("{:22} latency {lat:5} samples = {ms:5.2} ms", p.id);
        assert!(ms <= 25.0, "{}: {ms} ms", p.id);
    }
}

/// Output loudness of each preset relative to its input, on a speech-like signal at a typical
/// mic level. Presets are calibrated so switching between them does not jump in level.
#[test]
fn every_preset_keeps_speech_level_roughly_constant() {
    let len = SR as usize * 6;
    let input = speechlike(len, 0.3);
    let skip = SR as usize; // ignore the first second (latency, envelopes settling)
    let in_lufs = measure_loudness(&input[skip..], SR).lufs.expect("input loudness");
    let mut off = Vec::new();
    for p in builtin_presets() {
        let mut chain = build(&p.id);
        let out = run_blocks(&input, |b| chain.process(b));
        let out_lufs = measure_loudness(&out[skip..], SR).lufs.expect("output loudness");
        let delta = out_lufs - in_lufs;
        eprintln!("{:22} {in_lufs:6.1} LUFS in -> {out_lufs:6.1} LUFS out ({delta:+5.1} dB)", p.id);
        if delta.abs() > 3.0 {
            off.push(format!("{}: {delta:+.1} dB", p.id));
        }
    }
    assert!(off.is_empty(), "presets off by more than 3 dB: {off:?}");
}

#[test]
fn reset_makes_a_used_chain_behave_like_a_fresh_one() {
    let used_input = noise(SR as usize * 2, 0.5, 21);
    let probe = speechlike(SR as usize, 0.3);
    for id in BUILTIN_PRESET_IDS {
        let mut fresh = build(id);
        let expected = run_blocks(&probe, |b| fresh.process(b));
        let mut used = build(id);
        run_blocks(&used_input, |b| used.process(b));
        used.reset();
        let got = run_blocks(&probe, |b| used.process(b));
        let max_diff = expected.iter().zip(&got).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(max_diff < 1e-4, "{id}: differs by {max_diff} after reset");
    }
}

#[test]
fn chains_can_be_swapped_between_blocks() {
    // The engine builds the next chain off-thread and swaps it in between two blocks.
    let input = speechlike(SR as usize * 3, 0.3);
    let mut current = build(BUILTIN_PRESET_IDS[0]);
    let mut out = Vec::with_capacity(input.len());
    for (i, block) in input.chunks(BLOCK).enumerate() {
        if i > 0 && i % 25 == 0 {
            let next = BUILTIN_PRESET_IDS[(i / 25) % BUILTIN_PRESET_IDS.len()];
            let old = std::mem::replace(&mut current, build(next));
            drop(old);
        }
        let mut b = block.to_vec();
        current.process(&mut b);
        out.extend_from_slice(&b);
    }
    assert_eq!(out.len(), input.len());
    assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 16.0));
    assert!(rms_db(&out) > -40.0, "swapping chains silenced the output");
}
