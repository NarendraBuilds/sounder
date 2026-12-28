//! Mic gate (PRD FR-3.6). Soundboard audio is never gated — only the voice bus.

use sounder_model::GateMode;

pub struct MicGate {
    mode: GateMode,
    ptt_held: bool,
    open: bool,
    sample_rate: u32,
    threshold_db: f32,
    release_ms: u32,
}

impl MicGate {
    pub fn new(sample_rate: u32) -> Self {
        Self { mode: GateMode::SounderPtt, ptt_held: false, open: false, sample_rate, threshold_db: -45.0, release_ms: 150 }
    }

    pub fn set_mode(&mut self, mode: GateMode) {
        self.mode = mode;
    }

    pub fn set_ptt(&mut self, held: bool) {
        self.ptt_held = held;
    }

    pub fn set_vad_threshold_db(&mut self, db: f32) {
        self.threshold_db = db;
    }

    pub fn set_release_ms(&mut self, ms: u32) {
        self.release_ms = ms;
    }

    /// Apply the gate in place with short (~5 ms) gain ramps to avoid clicks.
    pub fn process(&mut self, buf: &mut [f32]) {
        // STUB: instant gate, no release hold, no VAD.
        self.open = match self.mode {
            GateMode::AlwaysOpen => true,
            GateMode::SounderPtt => self.ptt_held,
            GateMode::VoiceActivity => true,
        };
        if !self.open {
            buf.fill(0.0);
        }
        let _ = (self.sample_rate, self.threshold_db, self.release_ms);
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
}
