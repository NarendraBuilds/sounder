//! The engine's control thread. It owns the device streams ([`session::Session`]), disposes of
//! objects released by the audio thread, turns graph events into [`EngineEvent`]s, publishes
//! [`EngineStatus`] and runs the restart / hot-plug logic.

mod select;
mod session;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use parking_lot::Mutex;
use sounder_model::{AudioSettings, ClipId, EngineStatus, Meters, PlaybackEvent, PlaybackState};

use crate::EngineEvent;
use crate::core::CoreCell;
use crate::graph::{Garbage, GraphEvent, METER_FLOOR_DB, MeterBank};
use session::{Session, StatusInputs};

/// Worker loop period.
const TICK: Duration = Duration::from_millis(20);
/// Xrun-only status changes are published at most this often.
const XRUN_STATUS_INTERVAL: Duration = Duration::from_secs(1);
/// Attempts to grab the core after the streams stopped (an in-flight callback may still hold it).
const CORE_ATTEMPTS: u32 = 50;

/// A voice the control side knows about (from `play` until its `Stopped` event).
#[derive(Debug, Clone)]
pub(crate) struct VoiceInfo {
    /// Clip the voice plays.
    pub(crate) clip_id: ClipId,
    /// Clip duration, ms.
    pub(crate) dur_ms: u32,
}

/// State shared between the [`crate::Engine`] handle and the worker.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    /// Last published status.
    pub(crate) status: Mutex<EngineStatus>,
    /// Voices started and not yet reported stopped.
    pub(crate) voices: Mutex<HashMap<u64, VoiceInfo>>,
    /// Settings of the current / last start.
    pub(crate) settings: Mutex<AudioSettings>,
    /// A session is active (`play` is accepted).
    pub(crate) running: AtomicBool,
    /// The current session is headless.
    pub(crate) headless: AtomicBool,
    /// Latency of the installed voice chain, ms (`f32` bits).
    chain_latency_ms: AtomicU32,
}

impl Shared {
    /// Record the latency of a newly installed chain.
    pub(crate) fn set_chain_latency_ms(&self, ms: f32) {
        self.chain_latency_ms.store(ms.to_bits(), Ordering::Relaxed);
    }

    /// Latency of the installed voice chain, ms.
    pub(crate) fn chain_latency_ms(&self) -> f32 {
        f32::from_bits(self.chain_latency_ms.load(Ordering::Relaxed))
    }
}

/// Requests from the engine handle.
pub(crate) enum Request {
    /// (Re)start the streams.
    Start { settings: AudioSettings, headless: bool, reply: Sender<EngineStatus> },
    /// Stop the streams and drop every voice.
    Stop { reply: Sender<()> },
    /// End the worker thread.
    Shutdown,
}

/// Everything the worker thread owns.
pub(crate) struct Worker {
    pub(crate) core: Arc<CoreCell>,
    pub(crate) shared: Arc<Shared>,
    pub(crate) meters: Arc<MeterBank>,
    pub(crate) events: Sender<EngineEvent>,
    pub(crate) graph_events: rtrb::Consumer<GraphEvent>,
    pub(crate) garbage: rtrb::Consumer<Garbage>,
    pub(crate) requests: Receiver<Request>,
    pub(crate) block: usize,
}

/// Spawn the worker thread.
pub(crate) fn spawn(worker: Worker) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new().name("sounder-engine".into()).spawn(move || Runner::new(worker).run())
}

struct Runner {
    w: Worker,
    host: Option<cpal::Host>,
    session: Option<Session>,
    published: EngineStatus,
    published_at: Instant,
}

impl Runner {
    fn new(w: Worker) -> Self {
        Self { w, host: None, session: None, published: EngineStatus::default(), published_at: Instant::now() }
    }

    fn run(mut self) {
        loop {
            match self.w.requests.recv_timeout(TICK) {
                Ok(Request::Start { settings, headless, reply }) => {
                    self.start(settings, headless);
                    let _ = reply.send(self.w.shared.status.lock().clone());
                }
                Ok(Request::Stop { reply }) => {
                    self.stop();
                    let _ = reply.send(());
                }
                Ok(Request::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                    self.stop();
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.tick();
        }
    }

    fn start(&mut self, settings: AudioSettings, headless: bool) {
        if let Some(mut old) = self.session.take() {
            old.shutdown();
        }
        if !headless && self.host.is_none() {
            self.host = Some(cpal::default_host());
        }
        let host = if headless { None } else { self.host.as_ref() };
        tracing::info!(headless, "starting audio engine");
        let session = Session::start(Arc::clone(&self.w.core), self.w.block, settings, host, Instant::now());
        self.session = Some(session);
        self.w.shared.headless.store(headless, Ordering::Release);
        self.w.shared.running.store(true, Ordering::Release);
        self.publish_status(true);
    }

    fn stop(&mut self) {
        let Some(mut session) = self.session.take() else { return };
        tracing::info!("stopping audio engine");
        session.shutdown();
        drop(session);
        self.w.shared.running.store(false, Ordering::Release);
        for _ in 0..CORE_ATTEMPTS {
            let done = self.w.core.try_with(|core| {
                core.drain_commands();
                core.graph_mut().reset_voices();
            });
            if done.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        self.pump_events();
        self.dispose_garbage();
        // Voices that never reported (e.g. their command was still queued) end here too.
        let leftovers: Vec<(u64, VoiceInfo)> = self.w.shared.voices.lock().drain().collect();
        for (voice_id, info) in leftovers {
            self.emit(EngineEvent::Playback(PlaybackEvent {
                clip_id: info.clip_id,
                voice_id,
                state: PlaybackState::Stopped,
                pos_ms: 0,
                dur_ms: info.dur_ms,
            }));
        }
        self.w.meters.publish(&floor_meters());
        self.publish_status(true);
    }

    fn tick(&mut self) {
        self.dispose_garbage();
        self.pump_events();
        let host = self.host.as_ref();
        let devices_changed = match self.session.as_mut() {
            Some(s) => s.tick(host, Instant::now()),
            None => false,
        };
        if devices_changed {
            self.emit(EngineEvent::DevicesChanged);
        }
        if self.session.as_ref().is_none_or(|s| !s.has_driver()) {
            // Nobody runs blocks: apply control messages here so the ring never fills up and
            // released objects still come back through the garbage ring.
            self.w.core.try_with(|core| core.drain_commands());
        }
        self.publish_status(false);
    }

    fn dispose_garbage(&mut self) {
        while let Ok(g) = self.w.garbage.pop() {
            drop(g);
        }
    }

    fn pump_events(&mut self) {
        while let Ok(ev) = self.w.graph_events.pop() {
            match ev {
                GraphEvent::Voice { voice_id, state, pos_ms, dur_ms } => {
                    let clip_id = {
                        let mut voices = self.w.shared.voices.lock();
                        if state == PlaybackState::Stopped {
                            voices.remove(&voice_id).map(|v| v.clip_id)
                        } else {
                            voices.get(&voice_id).map(|v| v.clip_id.clone())
                        }
                    };
                    if let Some(clip_id) = clip_id {
                        self.emit(EngineEvent::Playback(PlaybackEvent { clip_id, voice_id, state, pos_ms, dur_ms }));
                    }
                }
                GraphEvent::ClipsActive(active) => self.emit(EngineEvent::ClipsActive(active)),
            }
        }
    }

    fn emit(&self, ev: EngineEvent) {
        // The receiver lives in the engine handle; a send can only fail while it is dropped.
        let _ = self.w.events.send(ev);
    }

    fn current_status(&self) -> EngineStatus {
        let chain_latency_ms = self.w.shared.chain_latency_ms();
        match self.session.as_ref() {
            Some(s) => s.status(StatusInputs { graph_latency_samples: self.w.meters.latency_samples(), chain_latency_ms }),
            None => EngineStatus { chain_latency_ms, ..EngineStatus::default() },
        }
    }

    /// Store the status and emit `EngineEvent::Status` when it changed (xrun-only changes at
    /// most once per [`XRUN_STATUS_INTERVAL`]).
    fn publish_status(&mut self, force: bool) {
        let status = self.current_status();
        let changed = status != self.published;
        let xruns_only = changed && EngineStatus { xruns: self.published.xruns, ..status.clone() } == self.published;
        *self.w.shared.status.lock() = status.clone();
        if !(force || changed) {
            return;
        }
        if xruns_only && !force && self.published_at.elapsed() < XRUN_STATUS_INTERVAL {
            return;
        }
        self.published = status.clone();
        self.published_at = Instant::now();
        self.emit(EngineEvent::Status(status));
    }
}

/// Meter values shown while stopped.
pub(crate) fn floor_meters() -> Meters {
    Meters { mic_rms_db: METER_FLOOR_DB, mic_peak_db: METER_FLOOR_DB, output_peak_db: METER_FLOOR_DB, ..Meters::default() }
}
