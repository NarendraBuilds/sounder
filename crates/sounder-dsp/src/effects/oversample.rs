//! 2× oversampling with a linear-phase 31-tap half-band FIR (Kaiser windowed sinc).
//!
//! Polyphase implementation: the upsampler needs 16 multiplies per input sample (the odd phase is
//! a pure delay), the downsampler 17. The round trip delays the signal by exactly
//! [`OVERSAMPLE_LATENCY`] base-rate samples.

/// Round-trip latency (base-rate samples) of [`Oversampler2x`].
pub const OVERSAMPLE_LATENCY: usize = 15;

const PHASE_TAPS: usize = 16;

/// Newest-first ring of 16 samples with contiguous reads.
#[derive(Debug, Clone)]
struct Ring16 {
    buf: [f32; 2 * PHASE_TAPS],
    pos: usize,
}

impl Ring16 {
    fn new() -> Self {
        Self { buf: [0.0; 2 * PHASE_TAPS], pos: 0 }
    }

    #[inline]
    fn push(&mut self, x: f32) {
        self.pos = (self.pos + PHASE_TAPS - 1) % PHASE_TAPS;
        self.buf[self.pos] = x;
        self.buf[self.pos + PHASE_TAPS] = x;
    }

    /// `slice()[i]` is the sample pushed `i` pushes ago.
    #[inline]
    fn slice(&self) -> &[f32] {
        &self.buf[self.pos..self.pos + PHASE_TAPS]
    }

    fn clear(&mut self) {
        self.buf = [0.0; 2 * PHASE_TAPS];
        self.pos = 0;
    }
}

/// Zeroth-order modified Bessel function (series), for the Kaiser window.
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = x / 2.0;
    for k in 1..50 {
        term *= half / k as f64;
        sum += term * term;
        if term * term < 1e-12 * sum {
            break;
        }
    }
    sum
}

/// Even-index taps `h[0], h[2], …, h[30]` of the 31-tap half-band lowpass (centre tap 0.5).
fn halfband_even_taps() -> [f32; PHASE_TAPS] {
    const LEN: usize = 31;
    const CENTER: f64 = 15.0;
    const BETA: f64 = 7.0;
    let mut h = [0f64; LEN];
    let i0b = bessel_i0(BETA);
    for (n, tap) in h.iter_mut().enumerate() {
        let d = n as f64 - CENTER;
        let sinc = if d == 0.0 { 0.5 } else { (std::f64::consts::PI * d / 2.0).sin() / (std::f64::consts::PI * d) };
        let r = d / CENTER;
        let w = bessel_i0(BETA * (1.0 - r * r).max(0.0).sqrt()) / i0b;
        *tap = sinc * w;
    }
    // Normalize to unity DC gain (centre tap stays 0.5 after scaling the side lobes).
    let side: f64 = h.iter().enumerate().filter(|(n, _)| *n != 15).map(|(_, v)| v).sum();
    let scale = 0.5 / side;
    let mut even = [0f32; PHASE_TAPS];
    for (i, e) in even.iter_mut().enumerate() {
        *e = (h[2 * i] * scale) as f32;
    }
    even
}

/// Runs a nonlinearity at twice the sample rate.
#[derive(Debug, Clone)]
pub struct Oversampler2x {
    taps: [f32; PHASE_TAPS],
    input: Ring16,
    even: Ring16,
    odd: Ring16,
}

impl Default for Oversampler2x {
    fn default() -> Self {
        Self::new()
    }
}

impl Oversampler2x {
    /// New oversampler with cleared state.
    pub fn new() -> Self {
        Self { taps: halfband_even_taps(), input: Ring16::new(), even: Ring16::new(), odd: Ring16::new() }
    }

    /// Process one base-rate sample through `shape` at 2× and return the decimated result
    /// (delayed by [`OVERSAMPLE_LATENCY`] samples).
    #[inline]
    pub fn process(&mut self, x: f32, shape: &mut impl FnMut(f32) -> f32) -> f32 {
        self.input.push(x);
        let hist = self.input.slice();
        let y0 = 2.0 * dot(&self.taps, hist);
        let y1 = hist[7];
        let v0 = shape(y0);
        let v1 = shape(y1);
        self.even.push(v0);
        let z = dot(&self.taps, self.even.slice()) + 0.5 * self.odd.slice()[7];
        self.odd.push(v1);
        z
    }

    /// Clear the filter state.
    pub fn reset(&mut self) {
        self.input.clear();
        self.even.clear();
        self.odd.clear();
    }
}

#[inline]
fn dot(a: &[f32; PHASE_TAPS], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_shape_is_a_pure_delay_at_dc_and_impulse_peak() {
        let mut os = Oversampler2x::new();
        let mut out = Vec::new();
        for n in 0..64 {
            out.push(os.process(if n == 0 { 1.0 } else { 0.0 }, &mut |v| v));
        }
        let (peak_idx, _) = out.iter().enumerate().fold((0, 0f32), |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m });
        assert_eq!(peak_idx, OVERSAMPLE_LATENCY);
        let mut os = Oversampler2x::new();
        let mut last = 0.0;
        for _ in 0..200 {
            last = os.process(1.0, &mut |v| v);
        }
        assert!((last - 1.0).abs() < 1e-4, "unity DC gain, got {last}");
    }

    #[test]
    fn passes_voice_band_sine() {
        let mut os = Oversampler2x::new();
        let sr = 48_000.0;
        let mut peak = 0f32;
        for n in 0..4800 {
            let x = (2.0 * std::f32::consts::PI * 3000.0 * n as f32 / sr).sin();
            let y = os.process(x, &mut |v| v);
            if n > 100 {
                peak = peak.max(y.abs());
            }
        }
        assert!((peak - 1.0).abs() < 0.02, "{peak}");
    }
}
