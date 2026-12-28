//! Real-time factor of every preset (and the full mic path) in engine-sized blocks.
//!
//! Run with `cargo test -p sounder-dsp --release --test bench -- --ignored --nocapture`.
//! Target: < 3 % of one core per preset.

mod common;

use std::time::{Duration, Instant};

use common::*;
use sounder_dsp::presets::builtin_presets;
use sounder_dsp::{Limiter, MicGate, NoiseSuppressor, VoiceChain};
use sounder_model::GateMode;

const SECONDS: usize = 10;

/// Best-of-3 wall time to process `input` with `f` in 480-sample blocks.
fn time(input: &[f32], mut f: impl FnMut(&mut [f32])) -> Duration {
    let mut buf = input.to_vec();
    (0..3)
        .map(|_| {
            buf.copy_from_slice(input);
            let t = Instant::now();
            for chunk in buf.chunks_mut(BLOCK) {
                f(chunk);
            }
            t.elapsed()
        })
        .min()
        .unwrap_or_default()
}

fn report(label: &str, elapsed: Duration) -> f64 {
    let rtf = elapsed.as_secs_f64() / SECONDS as f64;
    eprintln!("{label:24} {:8.2} ms for {SECONDS} s  RTF {rtf:.5}  = {:5.2} % of one core", elapsed.as_secs_f64() * 1e3, rtf * 100.0);
    rtf
}

#[test]
#[ignore = "benchmark: run with --release -- --ignored --nocapture"]
fn rtf_per_preset() {
    let input = speechlike(SR as usize * SECONDS, 0.3);
    let mut worst = 0.0f64;
    for p in builtin_presets() {
        let mut chain = VoiceChain::build(&p.chain, SR, BLOCK).expect("preset builds");
        worst = worst.max(report(&p.id, time(&input, |b| chain.process(b))));
    }

    let mut noise = NoiseSuppressor::new();
    noise.prime_thread();
    report("noise suppressor", time(&input, |b| noise.process(b)));
    let mut limiter = Limiter::new(SR, -1.0);
    report("limiter", time(&input, |b| limiter.process(b)));
    let mut gate = MicGate::new(SR);
    gate.set_mode(GateMode::VoiceActivity);
    report("gate (VAD)", time(&input, |b| gate.process(b)));

    // Heaviest realistic path: noise suppression + the most expensive preset + gate + limiter.
    let heaviest = builtin_presets()
        .into_iter()
        .max_by_key(|p| {
            let mut c = VoiceChain::build(&p.chain, SR, BLOCK).expect("preset builds");
            time(&input, |b| c.process(b))
        })
        .expect("presets exist");
    let mut chain = VoiceChain::build(&heaviest.chain, SR, BLOCK).expect("preset builds");
    report(&format!("full path ({})", heaviest.id), time(&input, |b| {
        noise.process(b);
        chain.process(b);
        gate.process(b);
        limiter.process(b);
    }));
    eprintln!("worst preset: {:.2} % of one core", worst * 100.0);
}
