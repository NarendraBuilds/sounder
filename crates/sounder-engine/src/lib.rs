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
//! * Control messages reach the audio thread through a lock-free ring; chain rebuilds happen off
//!   the audio thread and the finished [`sounder_dsp::VoiceChain`] is swapped in; replaced objects
//!   are sent back through a garbage ring and dropped off the audio thread.
//! * The audio thread registers with MMCSS "Pro Audio" via `sounder-platform`.
//! * Device loss (unplug) → status error + automatic restart attempts with backoff; while the
//!   virtual output is down a timer keeps the engine running (monitor, clip lifetimes, events).
//!
//! [`graph::AudioGraph`] is the device-independent DSP graph and is unit-testable without hardware.

mod core;
pub mod devices;
pub mod graph;
mod io;
pub mod resampler;
mod worker;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::Receiver;
use sounder_dsp::VoiceChain;
pub use sounder_model::deck::VolumeTarget;
use sounder_model::{AudioDevices, AudioSettings, ChainSpec, ClipId, EngineStatus, Meters, OverlapPolicy, PlaybackEvent};

use crate::core::{COMMAND_RING, Command, CoreCell, EngineCore};
use crate::graph::{AudioGraph, GraphConfig, GraphSettings, MAX_POLYPHONY_LIMIT, MeterBank, VoiceStart};
use crate::worker::{Request, Shared, VoiceInfo, Worker};

/// How long `start` waits for the devices to open.
const START_TIMEOUT: Duration = Duration::from_secs(15);
/// How long `stop` waits for the streams to close.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// Accepted engine block sizes.
const BLOCK_RANGE: (usize, usize) = (32, 4_800);

/// Engine errors.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// A named device does not exist.
    #[error("audio device not found: {0}")]
    DeviceNotFound(String),
    /// The audio backend or the engine's control machinery failed.
    #[error("audio backend error: {0}")]
    Backend(String),
    /// The voice chain could not be built.
    #[error("invalid voice chain: {0}")]
    Chain(String),
    /// The engine is not started.
    #[error("engine not running")]
    NotRunning,
    /// No voice slot is free.
    #[error("too many voices")]
    PolyphonyExceeded,
}

/// Fixed engine parameters.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Processing rate. The engine always runs at [`sounder_model::ENGINE_SAMPLE_RATE`] (clips
    /// are rendered at 48 kHz); other values are replaced by it.
    pub sample_rate: u32,
    /// Engine block size in samples (480 = 10 ms at 48 kHz).
    pub block_size: usize,
    /// Initial clip polyphony limit (oldest voice is stolen beyond it).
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
    /// Clip being played (reported back in [`PlaybackEvent`]s).
    pub clip_id: ClipId,
    /// Rendered clip, mono at 48 kHz.
    pub samples: Arc<[f32]>,
    /// Extra gain on top of the rendered clip (e.g. macro volume), dB.
    pub gain_db: f32,
    /// Restart at the end until stopped.
    pub looped: bool,
    /// What happens to clips already playing on the same route.
    pub overlap: OverlapPolicy,
    /// Virtual mic + monitor, or monitor only.
    pub route: Route,
    /// Send this clip through the active voice chain (PRD clip setting `apply_voice_fx`).
    pub apply_voice_fx: bool,
}

/// Something the app should know about.
#[derive(Debug, Clone)]
pub enum EngineEvent {
    /// A voice was queued, started, progressed (every ~250 ms) or stopped.
    Playback(PlaybackEvent),
    /// Engine status changed (devices, errors, latency, xruns at most once per second).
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
    events_rx: Receiver<EngineEvent>,
    next_voice: AtomicU64,
    commands: parking_lot::Mutex<rtrb::Producer<Command>>,
    shared: Arc<Shared>,
    meters: Arc<MeterBank>,
    requests: crossbeam_channel::Sender<Request>,
    worker: parking_lot::Mutex<Option<JoinHandle<()>>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        let _ = self.requests.send(Request::Shutdown);
        if let Some(join) = self.worker.lock().take() {
            let _ = join.join();
        }
    }
}

impl Engine {
    /// Create a stopped engine (spawns its worker thread; no device is opened until
    /// [`Engine::start`]).
    pub fn new(config: EngineConfig) -> Self {
        let config = EngineConfig {
            sample_rate: sounder_model::ENGINE_SAMPLE_RATE,
            block_size: config.block_size.clamp(BLOCK_RANGE.0, BLOCK_RANGE.1),
            max_polyphony: config.max_polyphony.clamp(1, MAX_POLYPHONY_LIMIT),
        };
        let settings = AudioSettings::default();
        let graph_config =
            GraphConfig { sample_rate: config.sample_rate, block_size: config.block_size, max_polyphony: config.max_polyphony };
        let (graph, channels) = AudioGraph::new(graph_config, &GraphSettings::from_settings(&settings));
        let meters = graph.meter_bank();
        let (commands_tx, commands_rx) = rtrb::RingBuffer::new(COMMAND_RING);
        let core = Arc::new(CoreCell::new(EngineCore::new(graph, commands_rx)));
        let (events_tx, events_rx) = crossbeam_channel::unbounded();
        let (requests_tx, requests_rx) = crossbeam_channel::unbounded();
        let shared = Arc::new(Shared::default());
        *shared.settings.lock() = settings;
        meters.publish(&worker::floor_meters());
        let join = worker::spawn(Worker {
            core,
            shared: Arc::clone(&shared),
            meters: Arc::clone(&meters),
            events: events_tx,
            graph_events: channels.events,
            garbage: channels.garbage,
            requests: requests_rx,
            block: config.block_size,
        });
        let join = match join {
            Ok(j) => Some(j),
            Err(e) => {
                tracing::error!(error = %e, "cannot spawn the engine worker thread");
                None
            }
        };
        Self {
            inner: Arc::new(Inner {
                config,
                events_rx,
                next_voice: AtomicU64::new(1),
                commands: parking_lot::Mutex::new(commands_tx),
                shared,
                meters,
                requests: requests_tx,
                worker: parking_lot::Mutex::new(join),
            }),
        }
    }

    /// Effective configuration.
    pub fn config(&self) -> &EngineConfig {
        &self.inner.config
    }

    /// Enumerate devices and detect virtual cables (VB-Audio CABLE, VoiceMeeter, BlackHole, …).
    pub fn list_devices(&self) -> AudioDevices {
        devices::list_devices()
    }

    /// Open devices per `settings` and start streaming. Calling again restarts with new devices.
    ///
    /// Device problems do not fail the call: a missing virtual output means monitor-only mode,
    /// a missing or failing device is retried in the background, and both are reported in the
    /// returned [`EngineStatus`] (`*_ok` flags and `last_error`). Errors are returned only when
    /// the engine itself cannot run ([`EngineError::Backend`]).
    pub fn start(&self, settings: &AudioSettings) -> Result<EngineStatus, EngineError> {
        self.request_start(settings, false)
    }

    /// Start without opening any audio device: blocks run on a timer, outputs are discarded.
    /// Clip lifetimes, events and meters behave as with devices (tests, servers without audio).
    pub fn start_headless(&self, settings: &AudioSettings) -> Result<EngineStatus, EngineError> {
        self.request_start(settings, true)
    }

    fn request_start(&self, settings: &AudioSettings, headless: bool) -> Result<EngineStatus, EngineError> {
        *self.inner.shared.settings.lock() = settings.clone();
        self.send(Command::Settings(GraphSettings::from_settings(settings)))?;
        let (reply, answer) = crossbeam_channel::bounded(1);
        self.inner
            .requests
            .send(Request::Start { settings: settings.clone(), headless, reply })
            .map_err(|_| EngineError::Backend("engine worker is not running".into()))?;
        answer.recv_timeout(START_TIMEOUT).map_err(|_| EngineError::Backend("timed out opening audio devices".into()))
    }

    /// Stop streaming: every voice ends (with `Stopped` events) and devices are closed.
    pub fn stop(&self) {
        let (reply, answer) = crossbeam_channel::bounded(1);
        if self.inner.requests.send(Request::Stop { reply }).is_ok() && answer.recv_timeout(STOP_TIMEOUT).is_err() {
            tracing::warn!("engine stop timed out");
        }
    }

    /// Apply changed settings. Restarts streams only when device names or buffer size changed;
    /// everything else (gains, gate mode, NS, ducking, limiter ceiling, monitor flags) is applied live.
    pub fn apply_settings(&self, settings: &AudioSettings) -> Result<EngineStatus, EngineError> {
        let previous = std::mem::replace(&mut *self.inner.shared.settings.lock(), settings.clone());
        let devices_changed = previous.input_device != settings.input_device
            || previous.virtual_output_device != settings.virtual_output_device
            || previous.monitor_device != settings.monitor_device
            || previous.buffer_ms != settings.buffer_ms;
        let running = self.inner.shared.running.load(Ordering::Acquire);
        let headless = self.inner.shared.headless.load(Ordering::Acquire);
        if running && devices_changed && !headless {
            return self.request_start(settings, false);
        }
        self.send(Command::Settings(GraphSettings::from_settings(settings)))?;
        Ok(self.status())
    }

    /// Latest status (updated by the worker every ~20 ms).
    pub fn status(&self) -> EngineStatus {
        self.inner.shared.status.lock().clone()
    }

    /// Latest meter values (updated by the audio thread every block; cheap to call at 20 Hz).
    pub fn meters(&self) -> Meters {
        self.inner.meters.snapshot()
    }

    /// Build the chain (on the calling thread, never the audio thread) and swap it in with a
    /// short crossfade. Returns the chain latency in ms.
    pub fn set_voice_chain(&self, spec: &ChainSpec) -> Result<f32, EngineError> {
        let sr = self.inner.config.sample_rate;
        let chain = VoiceChain::build(spec, sr, self.inner.config.block_size).map_err(|e| EngineError::Chain(e.to_string()))?;
        let latency_ms = chain.latency_samples() as f32 * 1000.0 / sr as f32;
        self.send(Command::Chain(Box::new(chain)))?;
        self.inner.shared.set_chain_latency_ms(latency_ms);
        Ok(latency_ms)
    }

    /// Voice FX on/off (crossfaded). Panic turns it off; turn it back on explicitly.
    pub fn set_fx_enabled(&self, enabled: bool) {
        self.send_or_log(Command::FxEnabled(enabled));
    }

    /// Preset-editor audition: while on, the voice chain is heard even with voice FX off (the
    /// FX setting itself is unchanged). Turn it off when the audition ends; panic also ends it.
    pub fn set_fx_audition(&self, on: bool) {
        self.send_or_log(Command::FxAudition(on));
    }

    /// Sounder push-to-talk state (only meaningful in `GateMode::SounderPtt`).
    pub fn set_ptt(&self, held: bool) {
        self.send_or_log(Command::Ptt(held));
    }

    /// While held, the voice bypasses the chain (A/B compare, PRD FR-2.3).
    pub fn set_ab_bypass(&self, held: bool) {
        self.send_or_log(Command::AbBypass(held));
    }

    /// Mute the voice (clips keep playing).
    pub fn set_mic_muted(&self, muted: bool) {
        self.send_or_log(Command::MicMuted(muted));
    }

    /// Bus volume in dB (≤ -100 dB = silent, capped at +12 dB). Setting the soundboard volume
    /// also lifts the soundboard mute applied by [`Engine::panic`].
    pub fn set_volume(&self, target: VolumeTarget, db: f32) {
        self.send_or_log(Command::Volume(target, db));
    }

    /// Change the clip polyphony limit (1..=[`graph::MAX_POLYPHONY_LIMIT`]).
    pub fn set_max_polyphony(&self, voices: usize) {
        self.send_or_log(Command::MaxPolyphony(voices));
    }

    /// Start a clip voice; returns its voice id. `Queue` overlap waits for the current voices to end.
    pub fn play(&self, req: PlayRequest) -> Result<u64, EngineError> {
        if !self.inner.shared.running.load(Ordering::Acquire) {
            return Err(EngineError::NotRunning);
        }
        let voice_id = self.inner.next_voice.fetch_add(1, Ordering::Relaxed);
        let sr = u64::from(self.inner.config.sample_rate);
        let dur_ms = u32::try_from(req.samples.len() as u64 * 1000 / sr).unwrap_or(u32::MAX);
        self.inner.shared.voices.lock().insert(voice_id, VoiceInfo { clip_id: req.clip_id, dur_ms });
        let start = VoiceStart {
            voice_id,
            samples: req.samples,
            gain_db: req.gain_db,
            looped: req.looped,
            overlap: req.overlap,
            route: req.route,
            apply_fx: req.apply_voice_fx,
        };
        if let Err(e) = self.send(Command::Play(start)) {
            self.inner.shared.voices.lock().remove(&voice_id);
            return Err(e);
        }
        Ok(voice_id)
    }

    /// Stop one voice (with a short fade-out).
    pub fn stop_voice(&self, voice_id: u64) {
        self.send_or_log(Command::StopVoice(voice_id));
    }

    /// Stop every voice of a clip (queued ones included).
    pub fn stop_clip(&self, clip_id: &str) {
        let ids: Vec<u64> =
            self.inner.shared.voices.lock().iter().filter(|(_, v)| v.clip_id == clip_id).map(|(&id, _)| id).collect();
        for id in ids {
            self.stop_voice(id);
        }
    }

    /// Stop every voice and clear the queue (short fades).
    pub fn stop_all(&self) {
        self.send_or_log(Command::StopAll);
    }

    /// Panic (PRD FR-5.6): stop all voices, clear the queue, bypass FX immediately (ending an
    /// audition) and mute the soundboard until the next clip played to the virtual mic
    /// ([`Route::Mixed`]), or until its volume is set again (or settings are applied).
    pub fn panic(&self) {
        self.send_or_log(Command::Panic);
    }

    /// Whether any voice of the clip is playing or queued.
    pub fn is_clip_playing(&self, clip_id: &str) -> bool {
        self.inner.shared.voices.lock().values().any(|v| v.clip_id == clip_id)
    }

    /// Clips with at least one playing or queued voice (sorted, unique).
    pub fn playing_clips(&self) -> Vec<ClipId> {
        let mut clips: Vec<ClipId> = self.inner.shared.voices.lock().values().map(|v| v.clip_id.clone()).collect();
        clips.sort();
        clips.dedup();
        clips
    }

    /// Engine event stream. All receivers share one queue: take it once (the app's event pump).
    pub fn events(&self) -> Receiver<EngineEvent> {
        self.inner.events_rx.clone()
    }

    fn send(&self, cmd: Command) -> Result<(), EngineError> {
        let mut tx = self.inner.commands.lock();
        tx.push(cmd).map_err(|_| EngineError::Backend("engine command queue is full".into()))
    }

    fn send_or_log(&self, cmd: Command) {
        if let Err(e) = self.send(cmd) {
            tracing::warn!(error = %e, "engine command dropped");
        }
    }
}

#[cfg(test)]
mod tests;
