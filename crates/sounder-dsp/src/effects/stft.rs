//! Streaming STFT phase-vocoder pitch shifter with identity phase locking and cepstral formant
//! handling. Used by `PitchShift`, `FormantShift`, `AutoTune` and the offline clip renderer.
//!
//! Per frame (Hann analysis/synthesis windows, 75 % overlap):
//! 1. Spectral peaks are picked; every bin belongs to the region of its nearest peak.
//! 2. Each peak's true frequency is estimated from the phase advance since the previous frame
//!    (parabolic interpolation on the first frame).
//! 3. Pitch shift (Laroche–Dolson): each region is moved by the integer number of bins closest
//!    to `(ratio − 1)·f_peak`, and its phases are rotated by an accumulator that advances by
//!    `hop·(ratio − 1)·ω_peak` per frame — identity phase locking keeps each region's internal
//!    phase relationships (no "phasiness"), and the accumulator makes the long-term output
//!    frequency exact.
//! 4. Formants: the spectral envelope is estimated by cepstral liftering (lifter ≈ 40 samples at
//!    48 kHz, i.e. below the pitch period of any voice up to ~1.2 kHz). Each moved bin is
//!    rescaled by `E(j / warp) / E(k)`, which re-imposes the original envelope (optionally warped
//!    by `warp`) on the shifted excitation. With `warp = None` the envelope moves with the pitch.
//!
//! The shifter is sample-accurate for any block size; its latency is `fft_size − 1` samples.
//! All buffers are allocated in [`StftShifter::new`]; [`StftShifter::tick`] never allocates.

use std::f32::consts::TAU;
use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use crate::util::{sanitize, wrap_phase};

/// Overlap factor: hop = fft_size / 4 (75 % overlap).
pub const OVERLAP: usize = 4;
/// Pitch ratio range accepted by [`StftShifter::set_ratio`] (±2 octaves).
pub const MIN_RATIO: f32 = 0.25;
/// Upper pitch ratio bound.
pub const MAX_RATIO: f32 = 4.0;
/// Cepstral lifter length at 48 kHz, in quefrency samples.
pub const LIFTER_48K: usize = 40;
/// Bounds of the per-bin formant correction (natural log): −40 dB … +20 dB.
const FORMANT_LOG_MIN: f32 = -4.6;
const FORMANT_LOG_MAX: f32 = 2.3;

/// FFT size for real-time use at `sample_rate`: 1024 at 48 kHz (21.3 ms latency), scaled with
/// the rate so the frame duration stays the same.
pub fn realtime_fft_size(sample_rate: u32) -> usize {
    scaled_fft_size(1024, sample_rate)
}

/// FFT size for offline rendering (better low-frequency resolution, latency irrelevant): 2048 at
/// 48 kHz.
pub fn offline_fft_size(sample_rate: u32) -> usize {
    scaled_fft_size(2048, sample_rate)
}

fn scaled_fft_size(at_48k: usize, sample_rate: u32) -> usize {
    let target = at_48k as f64 * sample_rate.max(1) as f64 / 48_000.0;
    // Nearest power of two (in the log domain), kept in a sane range.
    let exp = target.max(1.0).log2().round() as u32;
    (1usize << exp.clamp(8, 13)).clamp(256, 8192)
}

/// Streaming pitch / formant shifter. See the module docs.
pub struct StftShifter {
    n: usize,
    hop: usize,
    nbins: usize,
    ratio: f32,
    /// Formant envelope warp (`1 + percent/100`); `None` = envelope moves with the pitch.
    formant: Option<f32>,
    lifter: usize,
    window: Vec<f32>,
    /// `w² / Σw²` for the FFT-free identity path.
    window_sq: Vec<f32>,
    ola_scale: f32,
    in_fifo: Vec<f32>,
    out_fifo: Vec<f32>,
    accum: Vec<f32>,
    rover: usize,
    frame: Vec<f32>,
    spec: Vec<Complex<f32>>,
    prev_spec: Vec<Complex<f32>>,
    out_spec: Vec<Complex<f32>>,
    power: Vec<f32>,
    rot: Vec<f32>,
    new_rot: Vec<f32>,
    peaks: Vec<usize>,
    env: Vec<f32>,
    ceps: Vec<f32>,
    ceps_spec: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    has_prev: bool,
}

impl StftShifter {
    /// A shifter with frame size `fft_size` (rounded up to a power of two, 256..=8192) for
    /// `sample_rate` (only used to scale the cepstral lifter). Ratio 1, no formant processing.
    pub fn new(fft_size: usize, sample_rate: u32) -> Self {
        let n = fft_size.clamp(256, 8192).next_power_of_two();
        let hop = n / OVERLAP;
        let nbins = n / 2 + 1;
        let mut planner = RealFftPlanner::<f32>::new();
        let fwd = planner.plan_fft_forward(n);
        let inv = planner.plan_fft_inverse(n);
        let scratch_len = fwd.get_scratch_len().max(inv.get_scratch_len());
        let window: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos()).collect();
        // Periodic Hann² summed at 75 % overlap is exactly 1.5.
        let wsum = 1.5;
        let window_sq = window.iter().map(|w| w * w / wsum).collect();
        let lifter = ((LIFTER_48K as f64 * sample_rate.max(1) as f64 / 48_000.0).round() as usize).clamp(8, n / 4);
        Self {
            n,
            hop,
            nbins,
            ratio: 1.0,
            formant: None,
            lifter,
            window,
            window_sq,
            ola_scale: 1.0 / (n as f32 * wsum),
            in_fifo: vec![0.0; n],
            out_fifo: vec![0.0; hop],
            accum: vec![0.0; n],
            rover: n - hop,
            frame: vec![0.0; n],
            spec: vec![Complex::new(0.0, 0.0); nbins],
            prev_spec: vec![Complex::new(0.0, 0.0); nbins],
            out_spec: vec![Complex::new(0.0, 0.0); nbins],
            power: vec![0.0; nbins],
            rot: vec![0.0; nbins],
            new_rot: vec![0.0; nbins],
            peaks: Vec::with_capacity(nbins),
            env: vec![0.0; nbins],
            ceps: vec![0.0; n],
            ceps_spec: vec![Complex::new(0.0, 0.0); nbins],
            scratch: vec![Complex::new(0.0, 0.0); scratch_len],
            fwd,
            inv,
            has_prev: false,
        }
    }

    /// Set the pitch ratio (`2^(semitones/12)`), clamped to [`MIN_RATIO`]..=[`MAX_RATIO`].
    /// Takes effect at the next frame boundary (every `hop` samples).
    pub fn set_ratio(&mut self, ratio: f32) {
        self.ratio = if ratio.is_finite() { ratio.clamp(MIN_RATIO, MAX_RATIO) } else { 1.0 };
    }

    /// Current pitch ratio.
    pub fn ratio(&self) -> f32 {
        self.ratio
    }

    /// Formant handling: `None` lets the envelope move with the pitch; `Some(warp)` keeps the
    /// original envelope, stretched in frequency by `warp` (clamped to 0.25..=4).
    pub fn set_formant(&mut self, warp: Option<f32>) {
        self.formant = warp.map(|w| if w.is_finite() { w.clamp(0.25, 4.0) } else { 1.0 });
    }

    /// FFT frame size.
    pub fn fft_size(&self) -> usize {
        self.n
    }

    /// Hop size (frame advance).
    pub fn hop(&self) -> usize {
        self.hop
    }

    /// Input→output delay in samples (`fft_size − 1`).
    pub fn latency(&self) -> usize {
        self.n - 1
    }

    /// Process one sample.
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let fifo_latency = self.n - self.hop;
        self.in_fifo[self.rover] = sanitize(x);
        self.rover += 1;
        if self.rover >= self.n {
            self.rover = fifo_latency;
            self.process_frame();
            let hop = self.hop;
            let n = self.n;
            self.out_fifo.copy_from_slice(&self.accum[..hop]);
            self.accum.copy_within(hop..n, 0);
            self.accum[n - hop..].fill(0.0);
            self.in_fifo.copy_within(hop..n, 0);
        }
        sanitize(self.out_fifo[self.rover - fifo_latency])
    }

    /// Process a buffer in place.
    pub fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            *x = self.tick(*x);
        }
    }

    /// Clear all signal state (keeps ratio and formant settings).
    pub fn reset(&mut self) {
        self.in_fifo.fill(0.0);
        self.out_fifo.fill(0.0);
        self.accum.fill(0.0);
        self.rover = self.n - self.hop;
        self.rot.fill(0.0);
        self.prev_spec.fill(Complex::new(0.0, 0.0));
        self.has_prev = false;
    }

    fn process_frame(&mut self) {
        let shifting = (self.ratio - 1.0).abs() > 1e-5;
        if !shifting && self.formant.is_none() {
            // Identity: windowed overlap-add without the FFT round trip (bit-for-bit the same
            // reconstruction, much cheaper).
            for ((a, x), w) in self.accum.iter_mut().zip(&self.in_fifo).zip(&self.window_sq) {
                *a += x * w;
            }
            self.has_prev = false;
            self.rot.fill(0.0);
            return;
        }
        for ((f, x), w) in self.frame.iter_mut().zip(&self.in_fifo).zip(&self.window) {
            *f = x * w;
        }
        // Lengths are fixed at construction, so these cannot fail.
        let _ = self.fwd.process_with_scratch(&mut self.frame, &mut self.spec, &mut self.scratch);
        for (p, s) in self.power.iter_mut().zip(&self.spec) {
            *p = s.norm_sqr();
        }
        if self.formant.is_some() {
            self.compute_envelope();
        }
        if shifting {
            self.shift_spectrum();
        } else {
            let warp = self.formant.unwrap_or(1.0);
            for k in 0..self.nbins {
                self.out_spec[k] = self.spec[k] * self.formant_gain(k, k, warp);
            }
            self.rot.fill(0.0);
        }
        self.prev_spec.copy_from_slice(&self.spec);
        self.has_prev = true;
        let last = self.nbins - 1;
        self.out_spec[0].im = 0.0;
        self.out_spec[last].im = 0.0;
        let _ = self.inv.process_with_scratch(&mut self.out_spec, &mut self.frame, &mut self.scratch);
        let scale = self.ola_scale;
        for ((a, y), w) in self.accum.iter_mut().zip(&self.frame).zip(&self.window) {
            *a += y * w * scale;
        }
    }

    /// Smoothed log-magnitude envelope (natural log) via cepstral liftering.
    fn compute_envelope(&mut self) {
        for (c, p) in self.ceps_spec.iter_mut().zip(&self.power) {
            *c = Complex::new(0.5 * (p + 1e-12).ln(), 0.0);
        }
        let _ = self.inv.process_with_scratch(&mut self.ceps_spec, &mut self.ceps, &mut self.scratch);
        let n = self.n;
        let l = self.lifter;
        let inv_n = 1.0 / n as f32;
        for (i, c) in self.ceps.iter_mut().enumerate() {
            *c = if i <= l || i >= n - l { *c * inv_n } else { 0.0 };
        }
        // Half weight on the cut-off quefrency reduces envelope ripple.
        self.ceps[l] *= 0.5;
        self.ceps[n - l] *= 0.5;
        let _ = self.fwd.process_with_scratch(&mut self.ceps, &mut self.ceps_spec, &mut self.scratch);
        for (e, c) in self.env.iter_mut().zip(&self.ceps_spec) {
            *e = c.re;
        }
    }

    /// Gain applied to source bin `k` when it lands on output bin `j`.
    #[inline]
    fn formant_gain(&self, j: usize, k: usize, warp: f32) -> f32 {
        let pos = j as f32 / warp;
        let last = self.nbins - 1;
        let target = if pos >= last as f32 {
            self.env[last]
        } else {
            let i = pos as usize;
            let f = pos - i as f32;
            self.env[i] + (self.env[i + 1] - self.env[i]) * f
        };
        (target - self.env[k]).clamp(FORMANT_LOG_MIN, FORMANT_LOG_MAX).exp()
    }

    /// True frequency of the peak at bin `kp`, in (fractional) bins.
    fn peak_frequency(&self, kp: usize) -> f32 {
        let n = self.n;
        if self.has_prev {
            let z = self.spec[kp] * self.prev_spec[kp].conj();
            if z.re != 0.0 || z.im != 0.0 {
                let dphi = z.im.atan2(z.re);
                // Expected advance of bin kp over one hop, reduced mod 2π exactly.
                let expected = ((kp * self.hop) % n) as f32 * TAU / n as f32;
                let dev_bins = wrap_phase(dphi - expected) * n as f32 / (TAU * self.hop as f32);
                if dev_bins.abs() <= 1.0 {
                    return kp as f32 + dev_bins;
                }
            }
        }
        // Parabolic interpolation of the log power.
        let a = (self.power[kp - 1] + 1e-20).ln();
        let b = (self.power[kp] + 1e-20).ln();
        let c = (self.power[kp + 1] + 1e-20).ln();
        let den = a - 2.0 * b + c;
        let delta = if den.abs() > 1e-12 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
        kp as f32 + delta
    }

    fn shift_spectrum(&mut self) {
        let nb = self.nbins;
        let n = self.n as f32;
        let hop = self.hop as f32;
        let ratio = self.ratio;
        self.out_spec.fill(Complex::new(0.0, 0.0));
        self.peaks.clear();
        let max_p = self.power.iter().fold(0f32, |m, &p| m.max(p));
        let floor = max_p * 1e-10;
        for k in 1..nb - 1 {
            let p = self.power[k];
            if p > floor && p > self.power[k - 1] && p >= self.power[k + 1] {
                self.peaks.push(k);
            }
        }
        if self.peaks.is_empty() {
            self.rot.fill(0.0);
            return;
        }
        let np = self.peaks.len();
        for i in 0..np {
            let kp = self.peaks[i];
            let lo = if i == 0 { 0 } else { (self.peaks[i - 1] + kp) / 2 + 1 };
            let hi = if i + 1 == np { nb - 1 } else { (kp + self.peaks[i + 1]) / 2 };
            let f_bins = self.peak_frequency(kp);
            let omega = TAU * f_bins / n;
            let shift = ((ratio - 1.0) * f_bins).round() as isize;
            let rot = wrap_phase(self.rot[kp] + hop * (ratio - 1.0) * omega);
            let (s, c) = rot.sin_cos();
            let rotor = Complex::new(c, s);
            for k in lo..=hi {
                self.new_rot[k] = rot;
                let j = k as isize + shift;
                if j < 0 || j >= nb as isize {
                    continue;
                }
                let j = j as usize;
                let mut v = self.spec[k] * rotor;
                if let Some(warp) = self.formant {
                    v *= self.formant_gain(j, k, warp);
                }
                self.out_spec[j] += v;
            }
        }
        std::mem::swap(&mut self.rot, &mut self.new_rot);
    }
}

/// Duration-preserving offline pitch shift of a whole buffer (output length = input length,
/// latency compensated). `formant_warp` as in [`StftShifter::set_formant`].
pub fn shift_buffer(input: &[f32], sample_rate: u32, ratio: f32, formant_warp: Option<f32>) -> Vec<f32> {
    let mut shifter = StftShifter::new(offline_fft_size(sample_rate), sample_rate);
    shifter.set_ratio(ratio);
    shifter.set_formant(formant_warp);
    let latency = shifter.latency();
    let mut out = Vec::with_capacity(input.len());
    for (i, &x) in input.iter().chain(std::iter::repeat_n(&0.0, latency)).enumerate() {
        let y = shifter.tick(x);
        if i >= latency {
            out.push(y);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32, len: usize) -> Vec<f32> {
        (0..len).map(|n| 0.5 * (TAU * hz * n as f32 / 48_000.0).sin()).collect()
    }

    /// Frequency from positive-going zero crossings (linear interpolation).
    fn zc_freq(x: &[f32]) -> f32 {
        let mut first = None;
        let mut last = 0.0;
        let mut count = 0;
        for i in 1..x.len() {
            if x[i - 1] < 0.0 && x[i] >= 0.0 {
                let t = (i - 1) as f32 + x[i - 1] / (x[i - 1] - x[i]);
                if first.is_none() {
                    first = Some(t);
                } else {
                    count += 1;
                }
                last = t;
            }
        }
        count as f32 * 48_000.0 / (last - first.unwrap_or(0.0))
    }

    #[test]
    fn identity_ratio_is_a_pure_delay() {
        let mut s = StftShifter::new(1024, 48_000);
        let mut b = vec![0.0f32; 4096];
        b[100] = 1.0;
        s.process(&mut b);
        assert!((b[100 + 1023] - 1.0).abs() < 1e-5);
        assert!(b.iter().enumerate().all(|(i, v)| i == 1123 || v.abs() < 1e-5));
    }

    #[test]
    fn formant_only_neutral_reconstructs() {
        // Warp 1 → correction gain 1 everywhere: FFT round trip must be transparent.
        let mut s = StftShifter::new(1024, 48_000);
        s.set_formant(Some(1.0));
        let x = sine(300.0, 20_000);
        let mut y = x.clone();
        s.process(&mut y);
        for i in 4000..20_000 {
            assert!((y[i] - x[i - 1023]).abs() < 1e-3, "at {i}: {} vs {}", y[i], x[i - 1023]);
        }
    }

    #[test]
    fn octave_up_and_down_hit_target_frequency() {
        for (ratio, expect) in [(2.0f32, 440.0f32), (0.5, 110.0)] {
            let mut s = StftShifter::new(1024, 48_000);
            s.set_ratio(ratio);
            let mut y = sine(220.0, 48_000 * 2);
            s.process(&mut y);
            let f = zc_freq(&y[9600..]);
            assert!((f - expect).abs() / expect < 0.03, "ratio {ratio}: {f} Hz");
        }
    }

    #[test]
    fn offline_buffer_keeps_length() {
        let x = sine(220.0, 30_000);
        let y = shift_buffer(&x, 48_000, 1.5, Some(1.0));
        assert_eq!(y.len(), x.len());
        assert!(y.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn fft_size_scaling() {
        assert_eq!(realtime_fft_size(48_000), 1024);
        assert_eq!(realtime_fft_size(44_100), 1024);
        assert_eq!(realtime_fft_size(96_000), 2048);
        assert_eq!(offline_fft_size(48_000), 2048);
    }
}
