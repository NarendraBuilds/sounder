//! Soundboard bus: clip voices with gain, looping and click-free fades, a polyphony limit with
//! oldest-voice stealing, and the overlap policies (Overlap / StopOthers / Queue).
//!
//! Everything here runs on the audio thread: storage is preallocated (`Vec`/`VecDeque` with fixed
//! capacity) and finished sample buffers leave through the [`Outbox`] garbage ring.

use std::collections::VecDeque;
use std::sync::Arc;

use sounder_model::{OverlapPolicy, PlaybackState};

use super::outbox::{Garbage, GraphEvent, Outbox};
use crate::Route;

/// Upper bound for `max_polyphony` (the PRD default is 8).
pub const MAX_POLYPHONY_LIMIT: usize = 24;
/// Voice slots, including voices that are fading out.
const MAX_SLOTS: usize = 32;
/// Queued (not yet started) voices.
const MAX_QUEUE: usize = 32;

/// Fade-in applied to every voice start, ms.
pub const FADE_IN_MS: f32 = 3.0;
/// Fade-out used by `stop_voice` / `stop_clip` / `stop_all` / `StopOthers`.
pub const STOP_FADE_MS: f32 = 10.0;
/// Fade-out of a voice stolen by the polyphony limit.
pub const STEAL_FADE_MS: f32 = 5.0;
/// Fade-out used by panic.
pub const PANIC_FADE_MS: f32 = 3.0;
/// Interval between progress events of a playing voice.
pub const PROGRESS_INTERVAL_MS: u32 = 250;

/// Request to start a clip voice (the real-time form of [`crate::PlayRequest`]).
#[derive(Debug, Clone)]
pub struct VoiceStart {
    /// Engine-assigned id, unique per engine.
    pub voice_id: u64,
    /// Rendered clip, mono at the engine rate.
    pub samples: Arc<[f32]>,
    /// Per-voice gain, dB.
    pub gain_db: f32,
    /// Restart at the end until stopped.
    pub looped: bool,
    /// What to do with the voices already playing.
    pub overlap: OverlapPolicy,
    /// Virtual mic + monitor, or monitor only.
    pub route: Route,
    /// Feed this clip through the voice chain.
    pub apply_fx: bool,
}

struct Voice {
    id: u64,
    samples: Arc<[f32]>,
    pos: usize,
    gain: f32,
    looped: bool,
    route: Route,
    apply_fx: bool,
    env: f32,
    env_step: f32,
    stopping: bool,
    seq: u64,
    since_progress: usize,
    dur_ms: u32,
}

/// Output buses the pool renders into (all the same length, pre-zeroed by the caller).
pub(crate) struct Buses<'a> {
    /// `Mixed` voices without voice FX.
    pub mixed: &'a mut [f32],
    /// `Mixed` voices that go through the voice chain.
    pub fx: &'a mut [f32],
    /// `MonitorOnly` voices (previews).
    pub preview: &'a mut [f32],
}

pub(crate) struct VoicePool {
    voices: Vec<Voice>,
    queue: VecDeque<VoiceStart>,
    max_polyphony: usize,
    next_seq: u64,
    sample_rate: u32,
    fade_in: f32,
    stop_fade: usize,
    steal_fade: usize,
    panic_fade: usize,
    progress_interval: usize,
}

fn ms_to_samples(ms: f32, sr: u32) -> usize {
    sounder_dsp::util::ms_to_samples(ms, sr).max(1)
}

fn samples_to_ms(samples: usize, sr: u32) -> u32 {
    ((samples as u64 * 1000) / u64::from(sr.max(1))).min(u64::from(u32::MAX)) as u32
}

fn voice_gain(db: f32) -> f32 {
    if db.is_finite() { sounder_dsp::util::db_to_gain(db.clamp(-96.0, 24.0)) } else { 1.0 }
}

impl VoicePool {
    pub(crate) fn new(sample_rate: u32, max_polyphony: usize) -> Self {
        Self {
            voices: Vec::with_capacity(MAX_SLOTS),
            queue: VecDeque::with_capacity(MAX_QUEUE),
            max_polyphony: max_polyphony.clamp(1, MAX_POLYPHONY_LIMIT),
            next_seq: 0,
            sample_rate,
            fade_in: 1.0 / ms_to_samples(FADE_IN_MS, sample_rate) as f32,
            stop_fade: ms_to_samples(STOP_FADE_MS, sample_rate),
            steal_fade: ms_to_samples(STEAL_FADE_MS, sample_rate),
            panic_fade: ms_to_samples(PANIC_FADE_MS, sample_rate),
            progress_interval: ms_to_samples(PROGRESS_INTERVAL_MS as f32, sample_rate),
        }
    }

    /// Change the voice limit; excess voices (oldest first) fade out.
    pub(crate) fn set_max_polyphony(&mut self, n: usize) {
        self.max_polyphony = n.clamp(1, MAX_POLYPHONY_LIMIT);
        while self.active_count() > self.max_polyphony {
            self.steal_oldest();
        }
    }

    pub(crate) fn max_polyphony(&self) -> usize {
        self.max_polyphony
    }

    /// Voices currently producing sound (including fade-outs).
    pub(crate) fn voice_count(&self) -> usize {
        self.voices.len()
    }

    /// Voices not yet started because of `OverlapPolicy::Queue`.
    pub(crate) fn queued_count(&self) -> usize {
        self.queue.len()
    }

    /// Any `Mixed` voice is sounding (drives `ClipsActive`).
    pub(crate) fn any_mixed(&self) -> bool {
        self.voices.iter().any(|v| v.route == Route::Mixed)
    }

    /// A `Mixed` clip that is not routed through the voice chain is playing (drives ducking).
    pub(crate) fn duck_trigger(&self) -> bool {
        self.voices.iter().any(|v| v.route == Route::Mixed && !v.apply_fx && !v.stopping)
    }

    fn active_count(&self) -> usize {
        self.voices.iter().filter(|v| !v.stopping).count()
    }

    fn has_active(&self, route: Route) -> bool {
        self.voices.iter().any(|v| v.route == route && !v.stopping)
    }

    fn emit(out: &mut Outbox, voice_id: u64, state: PlaybackState, pos_ms: u32, dur_ms: u32) {
        out.event(GraphEvent::Voice { voice_id, state, pos_ms, dur_ms }, true);
    }

    fn reject(&self, start: VoiceStart, out: &mut Outbox) {
        let dur = samples_to_ms(start.samples.len(), self.sample_rate);
        Self::emit(out, start.voice_id, PlaybackState::Stopped, 0, dur);
        out.trash(Garbage::Samples(start.samples));
    }

    /// Start, queue or reject a voice according to its overlap policy.
    pub(crate) fn play(&mut self, start: VoiceStart, out: &mut Outbox) {
        match start.overlap {
            OverlapPolicy::Overlap => self.start_voice(start, out),
            OverlapPolicy::StopOthers => {
                let fade = self.stop_fade;
                for v in self.voices.iter_mut().filter(|v| v.route == start.route) {
                    begin_fade(v, fade);
                }
                self.drop_queued(|q| q.route == start.route, out);
                self.start_voice(start, out);
            }
            OverlapPolicy::Queue => {
                let waiting = self.has_active(start.route) || self.queue.iter().any(|q| q.route == start.route);
                if !waiting {
                    self.start_voice(start, out);
                } else if self.queue.len() < MAX_QUEUE {
                    let dur = samples_to_ms(start.samples.len(), self.sample_rate);
                    Self::emit(out, start.voice_id, PlaybackState::Queued, 0, dur);
                    self.queue.push_back(start);
                } else {
                    self.reject(start, out);
                }
            }
        }
    }

    fn steal_oldest(&mut self) {
        let fade = self.steal_fade;
        if let Some(v) = self.voices.iter_mut().filter(|v| !v.stopping).min_by_key(|v| v.seq) {
            begin_fade(v, fade);
        }
    }

    fn start_voice(&mut self, start: VoiceStart, out: &mut Outbox) {
        if start.samples.is_empty() {
            self.reject(start, out);
            return;
        }
        while self.active_count() >= self.max_polyphony {
            self.steal_oldest();
        }
        if self.voices.len() >= MAX_SLOTS {
            // Every slot is busy with fade-outs: cut the oldest one hard.
            if let Some(idx) = self.voices.iter().enumerate().filter(|(_, v)| v.stopping).min_by_key(|(_, v)| v.seq).map(|(i, _)| i) {
                let v = self.voices.swap_remove(idx);
                self.finish(v, out);
            }
        }
        if self.voices.len() >= MAX_SLOTS {
            self.reject(start, out);
            return;
        }
        let dur_ms = samples_to_ms(start.samples.len(), self.sample_rate);
        let seq = self.next_seq;
        self.next_seq += 1;
        Self::emit(out, start.voice_id, PlaybackState::Playing, 0, dur_ms);
        self.voices.push(Voice {
            id: start.voice_id,
            samples: start.samples,
            pos: 0,
            gain: voice_gain(start.gain_db),
            looped: start.looped,
            route: start.route,
            apply_fx: start.apply_fx && start.route == Route::Mixed,
            env: 0.0,
            env_step: self.fade_in,
            stopping: false,
            seq,
            since_progress: 0,
            dur_ms,
        });
    }

    fn finish(&self, v: Voice, out: &mut Outbox) {
        let pos_ms = samples_to_ms(v.pos.min(v.samples.len()), self.sample_rate);
        Self::emit(out, v.id, PlaybackState::Stopped, pos_ms, v.dur_ms);
        out.trash(Garbage::Samples(v.samples));
    }

    fn drop_queued(&mut self, pred: impl Fn(&VoiceStart) -> bool, out: &mut Outbox) {
        let mut i = 0;
        while i < self.queue.len() {
            if pred(&self.queue[i]) {
                if let Some(q) = self.queue.remove(i) {
                    self.reject(q, out);
                }
            } else {
                i += 1;
            }
        }
    }

    /// Fade out one voice, or drop it from the queue.
    pub(crate) fn stop_voice(&mut self, voice_id: u64, out: &mut Outbox) {
        let fade = self.stop_fade;
        if let Some(v) = self.voices.iter_mut().find(|v| v.id == voice_id) {
            begin_fade(v, fade);
            return;
        }
        self.drop_queued(|q| q.voice_id == voice_id, out);
    }

    /// Fade out everything and clear the queue (`panic` uses a shorter fade).
    pub(crate) fn stop_all(&mut self, fast: bool, out: &mut Outbox) {
        let fade = if fast { self.panic_fade } else { self.stop_fade };
        for v in &mut self.voices {
            begin_fade(v, fade);
        }
        self.drop_queued(|_| true, out);
    }

    /// Remove every voice immediately (engine stop). Not click-free by design: the output is
    /// going away anyway.
    pub(crate) fn clear(&mut self, out: &mut Outbox) {
        while let Some(v) = self.voices.pop() {
            self.finish(v, out);
        }
        self.drop_queued(|_| true, out);
    }

    /// Render all voices for one block, retire finished ones and start queued voices whose
    /// route became free.
    pub(crate) fn render(&mut self, buses: &mut Buses<'_>, out: &mut Outbox) {
        let mut i = 0;
        while i < self.voices.len() {
            let v = &mut self.voices[i];
            let bus: &mut [f32] = match (v.route, v.apply_fx) {
                (Route::MonitorOnly, _) => buses.preview,
                (Route::Mixed, true) => buses.fx,
                (Route::Mixed, false) => buses.mixed,
            };
            let (finished, rendered) = render_voice(v, bus);
            if finished {
                let v = self.voices.swap_remove(i);
                self.finish(v, out);
                continue;
            }
            v.since_progress += rendered;
            if v.since_progress >= self.progress_interval {
                v.since_progress -= self.progress_interval;
                let pos_ms = samples_to_ms(v.pos, self.sample_rate);
                let ev = GraphEvent::Voice { voice_id: v.id, state: PlaybackState::Playing, pos_ms, dur_ms: v.dur_ms };
                out.event(ev, false);
            }
            i += 1;
        }
        self.promote(out);
    }

    fn promote(&mut self, out: &mut Outbox) {
        for route in [Route::Mixed, Route::MonitorOnly] {
            if self.has_active(route) {
                continue;
            }
            if let Some(idx) = self.queue.iter().position(|q| q.route == route)
                && let Some(next) = self.queue.remove(idx)
            {
                self.start_voice(next, out);
            }
        }
    }
}

/// Start a fade-out from the current envelope level (no-op if already fading out faster).
fn begin_fade(v: &mut Voice, fade_samples: usize) {
    let step = -1.0 / fade_samples.max(1) as f32;
    if !v.stopping || step < v.env_step {
        v.env_step = step;
    }
    v.stopping = true;
}

/// Mix one voice into `out`. Returns (finished, samples rendered).
fn render_voice(v: &mut Voice, out: &mut [f32]) -> (bool, usize) {
    let data: &[f32] = &v.samples;
    let len = data.len();
    for (n, o) in out.iter_mut().enumerate() {
        if v.pos >= len {
            if v.looped && len > 0 {
                v.pos = 0;
            } else {
                return (true, n);
            }
        }
        if v.env_step != 0.0 {
            v.env += v.env_step;
            if v.env >= 1.0 {
                v.env = 1.0;
                v.env_step = 0.0;
            } else if v.env <= 0.0 {
                v.env = 0.0;
                return (true, n);
            }
        }
        *o += data[v.pos] * v.gain * v.env;
        v.pos += 1;
    }
    (!v.looped && v.pos >= len, out.len())
}
