//! Sounder real-time audio engine (PRD §6.1, §6.3, §10.1).
//!
//! ```text
//!  mic ─► [capture ring] ─► mic gain ─► noise suppression ─► gate(PTT/VAD) ─► voice chain ─┐
//!                                                                                         ├─► mixer ─► limiter ─► virtual mic (VB-Cable)
//!  clips (≤ max_polyphony voices) ──► soundboard bus (+ optional ducking of voice) ────────┘     └────► monitor (headphones)
//! ```
//!
//! * The **virtual-mic output callback is the master clock**: each callback pulls 480-sample
//!   (10 ms) blocks; the capture side feeds an `rtrb` ring, and a small drift-compensating
//!   resampler keeps the ring at its target fill (independent device clocks).
//! * The monitor output runs from its own callback fed by another ring.
//! * Control messages reach the audio thread through a lock-free ring; chain rebuilds happen on a
//!   worker thread and the finished [`sounder_dsp::VoiceChain`] is swapped in; replaced objects are
//!   sent back through a garbage ring and dropped off the audio thread.
//! * The audio thread registers with MMCSS "Pro Audio" via `sounder-platform`.
//! * Device loss (unplug) → status error + automatic restart attempts with backoff.
//!
//! [`graph::AudioGraph`] is the device-independent DSP graph and is unit-testable without hardware.

pub mod devices;
pub mod graph;

use std::sync::Arc;

use crossbeam_channel::Receiver;
use sounder_model::{AudioDevices, AudioSettings, ChainSpec, ClipId, EngineStatus, Meters, OverlapPolicy, PlaybackEvent};
pub use sounder_model::deck::VolumeTarget;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("audio device not found: {0}")]
    DeviceNotFound(String),
    #[error("audio backend error: {0}")]
    Backend(String),
    #[error("invalid voice chain: {0}")]
    Chain(String),
    #[error("engine not running")]
    NotRunning,
    #[error("too many voices")]
    PolyphonyExceeded,
}

#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub sample_rate: u32,
    /// Engine block size in samples (480 = 10 ms at 48 kHz).
    pub block_size: usize,
    pub max_polyphony: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self { sample_rate: sounder_model::ENGINE_SAMPLE_RATE, block_size: 480, max_polyphony: 8 }
    }
}

/// Where a clip is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// Virtual mic (teammates) + monitor when `monitor_clips` is on.
    Mixed,
    /// Monitor only (library preview / audition). Never reaches the virtual mic.
    MonitorOnly,
}

/// A request to start a clip voice. `samples` is the already-rendered clip (48 kHz mono, see
/// `sounder_dsp::render`); the engine never decodes files.
#[derive(Clone)]
pub struct PlayRequest {
    pub clip_id: ClipId,
    pub samples: Arc<[f32]>,
    /// Extra gain on top of the rendered clip (e.g. macro volume), dB.
    pub gain_db: f32,
    pub looped: bool,
    pub overlap: OverlapPolicy,
    pub route: Route,
    /// Send this clip through the active voice chain (PRD clip setting `apply_voice_fx`).
    pub apply_voice_fx: bool,
}

#[derive(Debug, Clone)]
pub enum EngineEvent {
    Playback(PlaybackEvent),
    Status(EngineStatus),
    /// True when at least one Mixed clip is sounding (drives auto-press-game-PTT and ducking UI).
    ClipsActive(bool),
    /// Input/output device list changed (hot-plug).
    DevicesChanged,
}

/// Thread-safe handle to the engine. Cheap to clone (`Arc` inside).
#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

struct Inner {
    config: EngineConfig,
    events_tx: crossbeam_channel::Sender<EngineEvent>,
    events_rx: Receiver<EngineEvent>,
    next_voice: std::sync::atomic::AtomicU64,
}

impl Engine {
    pub fn new(config: EngineConfig) -> Self {
        let (events_tx, events_rx) = crossbeam_channel::unbounded();
        Self { inner: Arc::new(Inner { config, events_tx, events_rx, next_voice: 1.into() }) }
    }

    pub fn config(&self) -> &EngineConfig {
        &self.inner.config
    }

    /// Enumerate devices and detect virtual cables (VB-Audio CABLE, VoiceMeeter, BlackHole, …).
    pub fn list_devices(&self) -> AudioDevices {
        devices::list_devices()
    }

    /// Open devices per `settings` and start streaming. Calling again restarts with new devices.
    /// If the virtual output can't be opened the engine still runs monitor-only and reports it in
    /// [`EngineStatus`].
    pub fn start(&self, settings: &AudioSettings) -> Result<EngineStatus, EngineError> {
        let _ = settings;
        Err(EngineError::Backend("engine not implemented yet".into()))
    }

    pub fn stop(&self) {}

    /// Apply changed settings. Restarts streams only when device names or buffer size changed;
    /// everything else (gains, gate mode, NS, ducking, limiter ceiling, monitor flags) is applied live.
    pub fn apply_settings(&self, settings: &AudioSettings) -> Result<EngineStatus, EngineError> {
        let _ = settings;
        Ok(self.status())
    }

    pub fn status(&self) -> EngineStatus {
        EngineStatus::default()
    }

    /// Latest meter values (updated by the audio thread every block; cheap to call at 20 Hz).
    pub fn meters(&self) -> Meters {
        Meters { mic_rms_db: -120.0, mic_peak_db: -120.0, output_peak_db: -120.0, ..Default::default() }
    }

    /// Build the chain off-thread and swap it in. Returns the chain latency in ms.
    pub fn set_voice_chain(&self, spec: &ChainSpec) -> Result<f32, EngineError> {
        let _ = spec;
        Ok(0.0)
    }

    pub fn set_fx_enabled(&self, enabled: bool) {
        let _ = enabled;
    }

    /// Sounder push-to-talk state (only meaningful in `GateMode::SounderPtt`).
    pub fn set_ptt(&self, held: bool) {
        let _ = held;
    }

    /// While held, the voice bypasses the chain (A/B compare, PRD FR-2.3).
    pub fn set_ab_bypass(&self, held: bool) {
        let _ = held;
    }

    pub fn set_mic_muted(&self, muted: bool) {
        let _ = muted;
    }

    pub fn set_volume(&self, target: VolumeTarget, db: f32) {
        let _ = (target, db);
    }

    pub fn set_max_polyphony(&self, voices: usize) {
        let _ = voices;
    }

    /// Start a clip voice; returns its voice id. `Queue` overlap waits for the current voices to end.
    pub fn play(&self, req: PlayRequest) -> Result<u64, EngineError> {
        let _ = req;
        Ok(self.inner.next_voice.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }

    /// Stop one voice (with a short fade-out).
    pub fn stop_voice(&self, voice_id: u64) {
        let _ = voice_id;
    }

    /// Stop every voice of a clip.
    pub fn stop_clip(&self, clip_id: &str) {
        let _ = clip_id;
    }

    pub fn stop_all(&self) {}

    /// Panic (PRD FR-5.6): stop all voices, clear the queue, bypass FX immediately.
    pub fn panic(&self) {}

    pub fn is_clip_playing(&self, clip_id: &str) -> bool {
        let _ = clip_id;
        false
    }

    pub fn playing_clips(&self) -> Vec<ClipId> {
        Vec::new()
    }

    /// Engine event stream. All receivers share one queue: take it once (the app's event pump).
    pub fn events(&self) -> Receiver<EngineEvent> {
        let _ = &self.inner.events_tx;
        self.inner.events_rx.clone()
    }
}
