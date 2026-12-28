//! The full mic path as the engine wires it: noise suppression → voice chain → mic gate →
//! output limiter.

mod common;

use common::*;
use sounder_dsp::presets::builtin_presets;
use sounder_dsp::util::db_to_gain;
use sounder_dsp::{Limiter, MicGate, NoiseSuppressor, VoiceChain};
use sounder_model::GateMode;

struct VoicePath {
    noise: NoiseSuppressor,
    chain: VoiceChain,
    gate: MicGate,
    limiter: Limiter,
}

impl VoicePath {
    fn new(chain: VoiceChain, ceiling_db: f32) -> Self {
        let mut noise = NoiseSuppressor::new();
        noise.prime_thread();
        let mut gate = MicGate::new(SR);
        gate.set_mode(GateMode::AlwaysOpen);
        Self { noise, chain, gate, limiter: Limiter::new(SR, ceiling_db) }
    }

    fn process(&mut self, b: &mut [f32]) {
        self.noise.process(b);
        self.chain.process(b);
        self.gate.process(b);
        self.limiter.process(b);
    }

    fn latency(&self) -> usize {
        self.noise.latency_samples() + self.chain.latency_samples() + self.limiter.latency_samples()
    }
}

#[test]
fn hot_input_never_exceeds_the_ceiling_through_any_preset() {
    let len = SR as usize * 3;
    let mut hot = speechlike(len, 10.0); // +20 dB over full scale
    for (i, v) in noise(len, 10.0, 5).into_iter().enumerate() {
        if (i / 4800) % 4 == 3 {
            hot[i] += v; // noise bursts
        }
    }
    for (i, v) in hot.iter_mut().enumerate() {
        if i % 9_600 == 0 {
            *v = if i % 19_200 == 0 { 10.0 } else { -10.0 }; // transients
        }
    }
    for ceiling_db in [-1.0f32, -3.0] {
        let ceiling = db_to_gain(ceiling_db);
        for p in builtin_presets() {
            let mut chain = VoiceChain::build(&p.chain, SR, BLOCK).expect("preset builds");
            // Presets with saturation/compression tame the input themselves: push the chain
            // output +20 dB too, so the limiter is always working hard.
            chain.set_output_gain_db(p.chain.output_gain_db + 20.0);
            let mut path = VoicePath::new(chain, ceiling_db);
            let mut most_reduction = 0.0f32;
            let out = run_blocks(&hot, |b| {
                path.process(b);
                most_reduction = most_reduction.max(path.limiter.reduction_db());
            });
            assert!(out.iter().all(|v| v.is_finite()), "{}: NaN/Inf", p.id);
            let pk = peak(&out);
            assert!(pk <= ceiling * (1.0 + 1e-6), "{} at {ceiling_db} dB: peak {pk} > {ceiling}", p.id);
            assert!(pk > ceiling * 0.9, "{}: limiter output unexpectedly quiet ({pk})", p.id);
            assert!(most_reduction > 6.0, "{}: limiter barely worked ({most_reduction} dB)", p.id);
        }
    }
}

#[test]
fn path_latency_is_the_sum_of_the_stages() {
    // With an identity chain the path is a pure delay: an impulse must come out at exactly the
    // reported latency (noise suppression disabled, so RNNoise does not eat the click).
    let mut path = VoicePath::new(VoiceChain::passthrough(SR, BLOCK), 0.0);
    path.noise.set_enabled(false);
    let mut input = vec![0.0f32; SR as usize / 2];
    input[1000] = 0.5;
    let out = run_blocks(&input, |b| path.process(b));
    let at = out.iter().enumerate().fold((0, 0.0f32), |(bi, bv), (i, v)| if v.abs() > bv { (i, v.abs()) } else { (bi, bv) }).0;
    assert_eq!(at, 1000 + path.latency(), "latency {}", path.latency());
    assert!((out[at] - 0.5).abs() < 1e-3, "{}", out[at]);
}

#[test]
fn gated_path_is_silent_without_ptt() {
    let chain = VoiceChain::build(&builtin_presets()[0].chain, SR, BLOCK).expect("preset builds");
    let mut path = VoicePath::new(chain, -1.0);
    path.gate.set_mode(GateMode::SounderPtt);
    path.gate.set_ptt(false);
    let out = run_blocks(&speechlike(SR as usize, 0.5), |b| path.process(b));
    assert!(peak(&out) < 1e-6, "{}", peak(&out));
    path.gate.set_ptt(true);
    let out = run_blocks(&speechlike(SR as usize, 0.5), |b| path.process(b));
    assert!(rms_db(&out[SR as usize / 2..]) > -40.0);
}
