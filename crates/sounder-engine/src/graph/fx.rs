//! The voice-chain slot: FX on/off and A/B bypass with a dry/wet crossfade, and click-free
//! chain swaps (old and new chain run in parallel for a few milliseconds).

use sounder_dsp::VoiceChain;
use sounder_dsp::util::sanitize;

use super::outbox::{Garbage, Outbox};
use super::smooth::Ramp;

/// Crossfade length for FX engage/disengage and chain swaps, ms.
pub const FX_XFADE_MS: f32 = 10.0;
/// Crossfade length when panic bypasses FX, ms.
pub const PANIC_XFADE_MS: f32 = 3.0;

pub(crate) struct FxSlot {
    chain: Box<VoiceChain>,
    old_chain: Option<Box<VoiceChain>>,
    swap: Ramp,
    /// The chain is currently being run (engaged, or still fading out).
    active: bool,
    enabled: bool,
    /// The preset editor is auditioning a chain: run it even while `enabled` is off.
    audition: bool,
    ab_bypass: bool,
    mix: Ramp,
    sample_rate: u32,
    block: usize,
    xfade: u32,
    panic_xfade: u32,
}

impl FxSlot {
    pub(crate) fn new(sample_rate: u32, block: usize) -> Self {
        let samples = |ms: f32| sounder_dsp::util::ms_to_samples(ms, sample_rate).max(1) as u32;
        Self {
            chain: Box::new(VoiceChain::passthrough(sample_rate, block)),
            old_chain: None,
            swap: Ramp::new(1.0),
            active: false,
            enabled: true,
            audition: false,
            ab_bypass: false,
            mix: Ramp::new(0.0),
            sample_rate,
            block,
            xfade: samples(FX_XFADE_MS),
            panic_xfade: samples(PANIC_XFADE_MS),
        }
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn set_audition(&mut self, on: bool) {
        self.audition = on;
    }

    pub(crate) fn auditioning(&self) -> bool {
        self.audition
    }

    pub(crate) fn set_ab_bypass(&mut self, held: bool) {
        self.ab_bypass = held;
    }

    /// Panic: disable FX (and end an audition) with a very short fade.
    pub(crate) fn panic(&mut self) {
        self.enabled = false;
        self.audition = false;
        self.mix.set(0.0, self.panic_xfade);
    }

    fn engaged(&self) -> bool {
        (self.enabled || self.audition) && !self.ab_bypass
    }

    /// Latency the slot currently adds to the voice, in samples.
    pub(crate) fn latency_samples(&self) -> usize {
        if self.active || self.engaged() { self.chain.latency_samples() } else { 0 }
    }

    /// Install a new chain. Returns `false` (and discards it) if it was built for another
    /// sample rate or a smaller block size.
    pub(crate) fn set_chain(&mut self, chain: Box<VoiceChain>, out: &mut Outbox) -> bool {
        if chain.sample_rate() != self.sample_rate || chain.max_block() < self.block {
            out.trash(Garbage::Chain(chain));
            return false;
        }
        let previous = std::mem::replace(&mut self.chain, chain);
        if self.active {
            if let Some(older) = self.old_chain.take() {
                out.trash(Garbage::Chain(older));
            }
            self.old_chain = Some(previous);
            self.swap.jump(0.0);
            self.swap.set(1.0, self.xfade);
        } else {
            out.trash(Garbage::Chain(previous));
        }
        true
    }

    /// Run the chain over `dry` (in place) using the scratch buffers `wet` and `wet_old`
    /// (same length as `dry`).
    pub(crate) fn process(&mut self, dry: &mut [f32], wet: &mut [f32], wet_old: &mut [f32], out: &mut Outbox) {
        let engaged = self.engaged();
        self.mix.set(if engaged { 1.0 } else { 0.0 }, self.xfade);
        if engaged && !self.active {
            self.chain.reset();
            self.active = true;
        }
        if !self.active {
            return;
        }
        wet.copy_from_slice(dry);
        self.chain.process(wet);
        if let Some(old) = self.old_chain.as_mut() {
            wet_old.copy_from_slice(dry);
            old.process(wet_old);
            for (w, &o) in wet.iter_mut().zip(wet_old.iter()) {
                let s = self.swap.next_value();
                let w_new = sanitize(*w);
                *w = sanitize(o) + (w_new - sanitize(o)) * s;
            }
            if self.swap.is_settled()
                && let Some(old) = self.old_chain.take()
            {
                out.trash(Garbage::Chain(old));
            }
        }
        for (d, &w) in dry.iter_mut().zip(wet.iter()) {
            let m = self.mix.next_value();
            *d += (sanitize(w) - *d) * m;
        }
        if !engaged && self.mix.is_settled() && self.mix.current() <= 0.0 {
            self.active = false;
            if let Some(old) = self.old_chain.take() {
                out.trash(Garbage::Chain(old));
            }
        }
    }
}
