//! Noise suppression using nnnoiseless (Rust port of RNNoise, BSD-3).
//!
//! RNNoise works on 480-sample (10 ms at 48 kHz) frames and delays its output by one frame.
//!
//! * **Direct mode** (every block a multiple of 480 samples, the engine's normal case): frames are
//!   denoised in place and the total latency is 480 samples.
//! * **Buffered mode**: the first time a block whose length is not a multiple of 480 arrives, the
//!   suppressor switches (stickily, until [`NoiseSuppressor::reset`]) to an internal FIFO, which
//!   supports any block size at a latency of `2·480 − 1` samples. The switch inserts one 10 ms
//!   gap of silence, once.
//!
//! The latency does not depend on [`NoiseSuppressor::set_enabled`]: while disabled, the voice
//! goes through a delay of the same length, so toggling never shifts the signal in time.
//! Toggling crossfades over 20 ms. On enable, RNNoise first runs for a few frames on the live
//! signal (its recurrent state needs to settle) before the crossfade starts. While fully
//! disabled RNNoise is not run at all (no CPU cost).
//!
//! Real-time behavior: no allocation, locking or blocking in `process`, with one caveat:
//! nnnoiseless' FFT keeps a per-thread plan cache that is filled on the first frame processed on
//! each thread. Call [`NoiseSuppressor::prime_thread`] once on the audio thread at stream start
//! (before steady-state processing) to take that one-time allocation out of the steady state.

use nnnoiseless::DenoiseState;

use crate::util::sanitize;

/// RNNoise frame length in samples (10 ms at 48 kHz).
pub const FRAME: usize = DenoiseState::FRAME_SIZE;
/// nnnoiseless expects 16-bit-scaled samples.
const SCALE: f32 = 32768.0;
/// Frames RNNoise runs on live audio after enabling before its output is faded in.
const WARMUP_FRAMES: u32 = 3;
/// Enable/disable crossfade length, samples (20 ms at 48 kHz).
const FADE_SAMPLES: f32 = 960.0;
/// Silent frames pushed through RNNoise on reset to flush its analysis history.
const FLUSH_FRAMES: usize = 4;
/// Output FIFO capacity in buffered mode (needs `2·FRAME − 1`).
const OUT_CAP: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Direct,
    Buffered,
}

/// Frame-level processor: RNNoise plus the matching dry delay and the enable crossfade.
struct Core {
    state: Box<DenoiseState<'static>>,
    enabled: bool,
    /// RNNoise is being run (enabled, or fading out).
    running: bool,
    warm: u32,
    /// Current wet amount, 0 = dry, 1 = denoised.
    mix: f32,
    vad: f32,
    /// Previous input frame: the dry signal delayed by exactly one frame.
    prev_dry: Vec<f32>,
    input: Vec<f32>,
    scaled: Vec<f32>,
    wet: Vec<f32>,
}

impl Core {
    fn new() -> Self {
        let mut core = Self {
            state: DenoiseState::new(),
            enabled: true,
            running: false,
            warm: 0,
            mix: 0.0,
            vad: 0.0,
            prev_dry: vec![0.0; FRAME],
            input: vec![0.0; FRAME],
            scaled: vec![0.0; FRAME],
            wet: vec![0.0; FRAME],
        };
        core.flush_state();
        core
    }

    /// Push silence through RNNoise (also initializes the FFT cache on the calling thread).
    fn flush_state(&mut self) {
        self.scaled.fill(0.0);
        for _ in 0..FLUSH_FRAMES {
            let _ = self.state.process_frame(&mut self.wet, &self.scaled);
        }
    }

    /// Process exactly one frame in place (latency: one frame).
    fn run(&mut self, frame: &mut [f32]) {
        debug_assert_eq!(frame.len(), FRAME);
        for (dst, &x) in self.input.iter_mut().zip(frame.iter()) {
            *dst = sanitize(x).clamp(-1.0, 1.0);
        }
        if self.enabled || self.mix > 0.0 {
            if !self.running {
                self.running = true;
                self.warm = 0;
            }
            for (dst, &x) in self.scaled.iter_mut().zip(self.input.iter()) {
                *dst = x * SCALE;
            }
            let vad = self.state.process_frame(&mut self.wet, &self.scaled);
            self.vad = if vad.is_finite() { vad.clamp(0.0, 1.0) } else { 0.0 };
        }
        let target = if self.enabled && self.warm >= WARMUP_FRAMES { 1.0 } else { 0.0 };
        let step = 1.0 / FADE_SAMPLES;
        for (i, out) in frame.iter_mut().enumerate() {
            let dry = self.prev_dry[i];
            self.mix = if self.mix < target { (self.mix + step).min(target) } else { (self.mix - step).max(target) };
            *out = if self.mix > 0.0 {
                let wet = self.wet[i] / SCALE;
                sanitize(dry + (wet - dry) * self.mix)
            } else {
                dry
            };
        }
        self.prev_dry.copy_from_slice(&self.input);
        if self.enabled {
            self.warm = (self.warm + 1).min(WARMUP_FRAMES);
        } else if self.mix <= 0.0 {
            self.running = false;
            self.vad = 0.0;
        }
    }

    fn reset(&mut self) {
        self.flush_state();
        self.running = false;
        self.warm = 0;
        self.mix = 0.0;
        self.vad = 0.0;
        self.prev_dry.fill(0.0);
    }
}

/// RNNoise noise suppressor for the 48 kHz mono voice bus. See the module docs for latency and
/// block-size behavior.
pub struct NoiseSuppressor {
    core: Core,
    mode: Mode,
    in_fifo: Vec<f32>,
    in_len: usize,
    out_ring: Vec<f32>,
    out_read: usize,
    out_len: usize,
}

impl Default for NoiseSuppressor {
    fn default() -> Self {
        Self::new()
    }
}

impl NoiseSuppressor {
    /// Allocate the RNNoise state and FIFOs (call off the audio thread). Starts enabled.
    pub fn new() -> Self {
        Self {
            core: Core::new(),
            mode: Mode::Direct,
            in_fifo: vec![0.0; FRAME],
            in_len: 0,
            out_ring: vec![0.0; OUT_CAP],
            out_read: 0,
            out_len: 0,
        }
    }

    /// Enable or disable suppression; the change is crossfaded (20 ms, after a 30 ms RNNoise
    /// warm-up when enabling).
    pub fn set_enabled(&mut self, enabled: bool) {
        self.core.enabled = enabled;
    }

    /// Whether suppression is (being) enabled.
    pub fn is_enabled(&self) -> bool {
        self.core.enabled
    }

    /// Run one silent frame on the calling thread so nnnoiseless' per-thread FFT cache is
    /// allocated now rather than during steady-state processing. Call once on the audio thread at
    /// stream start; it does not change the audible state.
    pub fn prime_thread(&mut self) {
        let mut scratch = [0.0f32; FRAME];
        let silence = [0.0f32; FRAME];
        // Silent input leaves the RNNoise analysis state at rest and is skipped by its network.
        let _ = self.core.state.process_frame(&mut scratch, &silence);
    }

    /// Denoise `buf` in place. Any length is accepted (see the module docs).
    pub fn process(&mut self, buf: &mut [f32]) {
        if self.mode == Mode::Direct && !buf.len().is_multiple_of(FRAME) {
            self.enter_buffered();
        }
        match self.mode {
            Mode::Direct => {
                for frame in buf.as_chunks_mut::<FRAME>().0 {
                    self.core.run(frame);
                }
            }
            Mode::Buffered => {
                for x in buf.iter_mut() {
                    self.in_fifo[self.in_len] = *x;
                    self.in_len += 1;
                    if self.in_len == FRAME {
                        self.in_len = 0;
                        self.core.run(&mut self.in_fifo);
                        let mut w = (self.out_read + self.out_len) % OUT_CAP;
                        for &v in &self.in_fifo {
                            self.out_ring[w] = v;
                            w = (w + 1) % OUT_CAP;
                        }
                        self.out_len += FRAME;
                    }
                    // Never empty here: the pre-fill of FRAME − 1 covers the wait for a frame.
                    if self.out_len > 0 {
                        *x = self.out_ring[self.out_read];
                        self.out_read = (self.out_read + 1) % OUT_CAP;
                        self.out_len -= 1;
                    } else {
                        *x = 0.0;
                    }
                }
            }
        }
    }

    fn enter_buffered(&mut self) {
        self.mode = Mode::Buffered;
        self.in_len = 0;
        self.out_ring.fill(0.0);
        self.out_read = 0;
        self.out_len = FRAME - 1;
    }

    /// Voice activity probability of the last frame (0..1), from RNNoise; 0 while disabled.
    pub fn vad_probability(&self) -> f32 {
        self.core.vad
    }

    /// Latency in samples: 480 in direct mode, 959 in buffered mode (independent of enable).
    pub fn latency_samples(&self) -> usize {
        match self.mode {
            Mode::Direct => FRAME,
            Mode::Buffered => 2 * FRAME - 1,
        }
    }

    /// Clear all buffered audio and return to direct mode (no reallocation). RNNoise's history
    /// is flushed with silence; if enabled, suppression fades back in after the warm-up.
    pub fn reset(&mut self) {
        self.core.reset();
        self.mode = Mode::Direct;
        self.in_fifo.fill(0.0);
        self.in_len = 0;
        self.out_ring.fill(0.0);
        self.out_read = 0;
        self.out_len = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::Rng;
    use std::f32::consts::TAU;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    fn noise(n: usize, amp: f32, seed: u64) -> Vec<f32> {
        let mut r = Rng::new(seed);
        (0..n).map(|_| amp * r.bipolar()).collect()
    }

    /// Speech-like test signal: a glottal pulse train with a moving pitch through two vowel
    /// formant resonators, gated into syllables.
    pub(crate) fn speechlike(n: usize, amp: f32) -> Vec<f32> {
        use crate::effects::biquad::Biquad;
        use sounder_model::FilterKind;
        let sr = 48_000.0;
        let mut f1 = Biquad::design(FilterKind::BandPass, 48_000, 700.0, 4.0, 0.0);
        let mut f2 = Biquad::design(FilterKind::BandPass, 48_000, 1200.0, 5.0, 0.0);
        let mut f3 = Biquad::design(FilterKind::BandPass, 48_000, 2600.0, 6.0, 0.0);
        let mut phase = 0.0f32;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / sr;
            let f0 = 130.0 + 25.0 * (TAU * 0.7 * t).sin() + 10.0 * (TAU * 3.1 * t).sin();
            phase += f0 / sr;
            let pulse = if phase >= 1.0 {
                phase -= 1.0;
                1.0
            } else {
                0.0
            };
            let v = 4.0 * f1.tick(pulse) + 3.0 * f2.tick(pulse) + 1.5 * f3.tick(pulse);
            let syl = (0.5 - 0.5 * (TAU * 3.5 * t).cos()).powf(0.7);
            out.push(v * syl);
        }
        let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-9);
        out.iter_mut().for_each(|v| *v *= amp / peak);
        out
    }

    #[test]
    fn lowers_stationary_noise() {
        let mut ns = NoiseSuppressor::new();
        let mut b = noise(48_000 * 3, 0.03, 7);
        let in_rms = rms(&b[48_000..]);
        for chunk in b.chunks_mut(480) {
            ns.process(chunk);
        }
        let out_rms = rms(&b[48_000..]);
        let reduction = 20.0 * (in_rms / out_rms.max(1e-9)).log10();
        assert!(reduction > 10.0, "only {reduction} dB");
    }

    #[test]
    fn keeps_voiced_signal() {
        let mut ns = NoiseSuppressor::new();
        let clean = speechlike(48_000 * 3, 0.3);
        let nz = noise(clean.len(), 0.01, 9);
        let mut b: Vec<f32> = clean.iter().zip(&nz).map(|(a, b)| a + b).collect();
        for chunk in b.chunks_mut(480) {
            ns.process(chunk);
        }
        // Compare against the clean signal, aligned by the latency.
        let lat = ns.latency_samples();
        let out = &b[48_000 + lat..];
        let reference = &clean[48_000..clean.len() - lat];
        let ratio_db = 20.0 * (rms(out) / rms(reference)).log10();
        assert!(ratio_db > -6.0, "voice attenuated by {ratio_db} dB");
        assert!(ns.vad_probability() >= 0.0 && ns.vad_probability() <= 1.0);
    }

    #[test]
    fn disabled_is_pure_delay_with_same_latency() {
        let mut ns = NoiseSuppressor::new();
        ns.set_enabled(false);
        let input = noise(4800, 0.5, 3);
        let mut b = input.clone();
        for chunk in b.chunks_mut(480) {
            ns.process(chunk);
        }
        assert_eq!(ns.latency_samples(), FRAME);
        for i in FRAME..b.len() {
            assert_eq!(b[i], input[i - FRAME]);
        }
        assert_eq!(ns.vad_probability(), 0.0);
    }

    #[test]
    fn odd_blocks_switch_to_buffered_mode() {
        let mut ns = NoiseSuppressor::new();
        ns.set_enabled(false);
        let input = noise(9600, 0.5, 5);
        let mut b = input.clone();
        let mut pos = 0;
        let sizes = [100usize, 1, 333, 480, 7, 960, 64];
        let mut k = 0;
        while pos < b.len() {
            let n = sizes[k % sizes.len()].min(b.len() - pos);
            ns.process(&mut b[pos..pos + n]);
            pos += n;
            k += 1;
        }
        let lat = ns.latency_samples();
        assert_eq!(lat, 2 * FRAME - 1);
        for i in lat..b.len() {
            assert_eq!(b[i], input[i - lat], "sample {i}");
        }
    }

    #[test]
    fn toggling_is_click_free_and_bounded() {
        let mut ns = NoiseSuppressor::new();
        let mut b = speechlike(48_000 * 2, 0.5);
        for (k, chunk) in b.chunks_mut(480).enumerate() {
            if k % 20 == 10 {
                ns.set_enabled(k % 40 != 10);
            }
            ns.process(chunk);
        }
        assert!(b.iter().all(|v| v.is_finite() && v.abs() <= 1.5));
        // No sample-to-sample jump much larger than the signal's own slope.
        let max_step = b.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(max_step < 0.5, "{max_step}");
    }

    #[test]
    fn non_finite_input_is_sanitized_and_reset_clears() {
        let mut ns = NoiseSuppressor::new();
        let mut b = vec![f32::NAN; 960];
        b[10] = f32::INFINITY;
        ns.process(&mut b);
        assert!(b.iter().all(|v| v.is_finite()));
        let mut loud = noise(4800, 0.9, 1);
        ns.process(&mut loud);
        ns.reset();
        let mut z = vec![0.0f32; 4800];
        ns.process(&mut z);
        assert!(z.iter().all(|v| v.abs() < 1e-3), "{}", z.iter().fold(0.0f32, |m, v| m.max(v.abs())));
        ns.prime_thread();
    }
}
