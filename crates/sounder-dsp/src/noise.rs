//! Noise suppression using nnnoiseless (Rust port of RNNoise, BSD-3).
//! RNNoise works on 480-sample frames at 48 kHz; arbitrary block sizes are buffered internally,
//! adding one frame (10 ms) of latency.

pub struct NoiseSuppressor {
    enabled: bool,
}

impl Default for NoiseSuppressor {
    fn default() -> Self {
        Self::new()
    }
}

impl NoiseSuppressor {
    pub fn new() -> Self {
        Self { enabled: true }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        // STUB: passthrough.
        let _ = buf;
    }

    /// Voice activity probability of the last frame (0..1), from RNNoise.
    pub fn vad_probability(&self) -> f32 {
        0.0
    }

    pub fn latency_samples(&self) -> usize {
        if self.enabled { 480 } else { 0 }
    }

    pub fn reset(&mut self) {}
}
