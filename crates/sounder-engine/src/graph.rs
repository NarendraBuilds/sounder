//! The device-independent DSP graph (unit-testable without hardware).
//!
//! ```text
//! mic ─► mic gain ─► noise suppression ─► gate (PTT / always / VAD) ─► mute ─┐
//!                                       clips with apply_voice_fx ─► (+) ◄──┘
//!                                                                     │
//!                                       voice chain (FX on or auditioning, A/B not held) ─► voice volume ─► ducking ─┐
//! clips (Mixed) ─► soundboard volume ──────────────────────────────────────────────────────────── (+) ─► limiter ─► virtual mic
//!
//! monitor = previews (MonitorOnly) + clips (monitor_clips) + processed voice (monitor_voice)
//!           ─► monitor volume ─► monitor limiter ─► headphones
//! ```
//!
//! Everything in [`AudioGraph::process_block`] and the control methods is real-time safe: no
//! allocation, locking or blocking. Objects the graph releases (replaced chains, finished clip
//! buffers) leave through [`GraphChannels::garbage`]; state changes leave through
//! [`GraphChannels::events`].

mod fx;
mod meters;
mod outbox;
mod smooth;
mod voices;

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Instant;

use sounder_dsp::util::{db_to_gain, sanitize};
use sounder_dsp::{Limiter, MicGate, NoiseSuppressor, VoiceChain};
use sounder_model::{AudioSettings, GateMode, Meters, deck::VolumeTarget};

use crate::Route;

pub use meters::{METER_FLOOR_DB, MeterBank};
pub use outbox::{Garbage, GraphEvent};
pub use voices::{FADE_IN_MS, MAX_POLYPHONY_LIMIT, PANIC_FADE_MS, PROGRESS_INTERVAL_MS, STEAL_FADE_MS, STOP_FADE_MS, VoiceStart};

use fx::FxSlot;
use meters::LevelMeter;
use outbox::Outbox;
use smooth::{Ramp, one_pole_coeff};
use voices::{Buses, VoicePool};

/// Gain-change ramp for volumes, mute and mic gain, ms.
pub const GAIN_RAMP_MS: f32 = 10.0;
/// Ducking attack / release time constants, seconds.
pub const DUCK_ATTACK_S: f32 = 0.010;
/// See [`DUCK_ATTACK_S`].
pub const DUCK_RELEASE_S: f32 = 0.250;
/// Ceiling used when `allow_loud_clips` is on (the limiter is never disabled).
pub const LOUD_CEILING_DB: f32 = -0.1;
/// Ceiling of the monitor (headphone) limiter.
pub const MONITOR_CEILING_DB: f32 = -1.0;
/// Volumes at or below this are treated as fully muted.
pub const MUTE_FLOOR_DB: f32 = -100.0;
/// Largest accepted bus volume, dB.
pub const MAX_VOLUME_DB: f32 = 12.0;

/// Fixed parameters of a graph instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphConfig {
    /// Processing rate (48 kHz in the engine).
    pub sample_rate: u32,
    /// Largest block processed at once; longer calls are split.
    pub block_size: usize,
    /// Initial clip polyphony limit.
    pub max_polyphony: usize,
}

impl Default for GraphConfig {
    fn default() -> Self {
        Self { sample_rate: sounder_model::ENGINE_SAMPLE_RATE, block_size: 480, max_polyphony: 8 }
    }
}

/// The live (non-device) part of [`AudioSettings`], small and `Copy` so it can be sent to the
/// audio thread without allocation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GraphSettings {
    /// See [`AudioSettings::noise_suppression`].
    pub noise_suppression: bool,
    /// See [`AudioSettings::mic_gain_db`].
    pub mic_gain_db: f32,
    /// See [`AudioSettings::gate_mode`].
    pub gate_mode: GateMode,
    /// See [`AudioSettings::vad_threshold_db`].
    pub vad_threshold_db: f32,
    /// See [`AudioSettings::gate_release_ms`].
    pub gate_release_ms: u32,
    /// See [`AudioSettings::monitor_clips`].
    pub monitor_clips: bool,
    /// See [`AudioSettings::monitor_voice`].
    pub monitor_voice: bool,
    /// See [`AudioSettings::monitor_volume_db`].
    pub monitor_volume_db: f32,
    /// See [`AudioSettings::soundboard_volume_db`].
    pub soundboard_volume_db: f32,
    /// See [`AudioSettings::voice_volume_db`].
    pub voice_volume_db: f32,
    /// See [`AudioSettings::mic_muted`].
    pub mic_muted: bool,
    /// See [`AudioSettings::ducking_enabled`].
    pub ducking_enabled: bool,
    /// See [`AudioSettings::ducking_db`].
    pub ducking_db: f32,
    /// See [`AudioSettings::limiter_ceiling_db`].
    pub limiter_ceiling_db: f32,
    /// See [`AudioSettings::allow_loud_clips`].
    pub allow_loud_clips: bool,
}

impl GraphSettings {
    /// Extract the live settings.
    pub fn from_settings(s: &AudioSettings) -> Self {
        Self {
            noise_suppression: s.noise_suppression,
            mic_gain_db: s.mic_gain_db,
            gate_mode: s.gate_mode,
            vad_threshold_db: s.vad_threshold_db,
            gate_release_ms: s.gate_release_ms,
            monitor_clips: s.monitor_clips,
            monitor_voice: s.monitor_voice,
            monitor_volume_db: s.monitor_volume_db,
            soundboard_volume_db: s.soundboard_volume_db,
            voice_volume_db: s.voice_volume_db,
            mic_muted: s.mic_muted,
            ducking_enabled: s.ducking_enabled,
            ducking_db: s.ducking_db,
            limiter_ceiling_db: s.limiter_ceiling_db,
            allow_loud_clips: s.allow_loud_clips,
        }
    }

    /// Limiter ceiling actually used on the virtual mic, dBFS.
    pub fn effective_ceiling_db(&self) -> f32 {
        if self.allow_loud_clips {
            LOUD_CEILING_DB
        } else if self.limiter_ceiling_db.is_finite() {
            self.limiter_ceiling_db.clamp(-24.0, LOUD_CEILING_DB)
        } else {
            sounder_model::DEFAULT_LIMITER_CEILING_DB
        }
    }
}

impl Default for GraphSettings {
    fn default() -> Self {
        Self::from_settings(&AudioSettings::default())
    }
}

/// Bus volume in dB → linear gain (non-finite = unity, ≤ [`MUTE_FLOOR_DB`] = silence).
pub fn volume_gain(db: f32) -> f32 {
    if !db.is_finite() {
        1.0
    } else if db <= MUTE_FLOOR_DB {
        0.0
    } else {
        db_to_gain(db.min(MAX_VOLUME_DB))
    }
}

/// Receiving ends of the graph's outgoing rings.
pub struct GraphChannels {
    /// Voice state changes, progress and `ClipsActive` transitions.
    pub events: rtrb::Consumer<GraphEvent>,
    /// Objects to drop on a non-real-time thread.
    pub garbage: rtrb::Consumer<Garbage>,
}

/// Per-block scratch buffers (allocated once).
struct Scratch {
    vox: Vec<f32>,
    wet: Vec<f32>,
    wet_old: Vec<f32>,
    mixed: Vec<f32>,
    fx: Vec<f32>,
    preview: Vec<f32>,
    gains: Vec<f32>,
    virt: Vec<f32>,
    mon: Vec<f32>,
}

impl Scratch {
    fn new(block: usize) -> Self {
        let v = || vec![0.0f32; block];
        Self { vox: v(), wet: v(), wet_old: v(), mixed: v(), fx: v(), preview: v(), gains: v(), virt: v(), mon: v() }
    }
}

/// The whole voice + soundboard + monitor graph.
pub struct AudioGraph {
    config: GraphConfig,
    settings: GraphSettings,
    ramp: u32,
    ns: NoiseSuppressor,
    ns_enabled: bool,
    gate: MicGate,
    limiter: Limiter,
    monitor_limiter: Limiter,
    fx: FxSlot,
    mic_gain: Ramp,
    mute: Ramp,
    voice_gain: Ramp,
    sb_gain: Ramp,
    sb_muted: bool,
    mon_gain: Ramp,
    duck_env: f32,
    duck_attack: f32,
    duck_release: f32,
    pool: VoicePool,
    outbox: Outbox,
    clips_active: bool,
    scratch: Scratch,
    meters: Arc<MeterBank>,
    mic_meter: LevelMeter,
    out_meter: LevelMeter,
    dsp_load: f32,
}

impl AudioGraph {
    /// Build a graph (allocates; call off the audio thread).
    pub fn new(config: GraphConfig, settings: &GraphSettings) -> (Self, GraphChannels) {
        let config = GraphConfig {
            sample_rate: config.sample_rate.max(1),
            block_size: config.block_size.clamp(1, 16_384),
            max_polyphony: config.max_polyphony,
        };
        let sr = config.sample_rate;
        let (outbox, events, garbage) = Outbox::new();
        let mut graph = Self {
            config,
            settings: *settings,
            ramp: sounder_dsp::util::ms_to_samples(GAIN_RAMP_MS, sr).max(1) as u32,
            ns: NoiseSuppressor::new(),
            ns_enabled: true,
            gate: MicGate::new(sr),
            limiter: Limiter::new(sr, settings.effective_ceiling_db()),
            monitor_limiter: Limiter::new(sr, MONITOR_CEILING_DB),
            fx: FxSlot::new(sr, config.block_size),
            mic_gain: Ramp::new(1.0),
            mute: Ramp::new(1.0),
            voice_gain: Ramp::new(1.0),
            sb_gain: Ramp::new(1.0),
            sb_muted: false,
            mon_gain: Ramp::new(1.0),
            duck_env: 1.0,
            duck_attack: one_pole_coeff(DUCK_ATTACK_S, sr),
            duck_release: one_pole_coeff(DUCK_RELEASE_S, sr),
            pool: VoicePool::new(sr, config.max_polyphony),
            outbox,
            clips_active: false,
            scratch: Scratch::new(config.block_size),
            meters: Arc::new(MeterBank::default()),
            mic_meter: LevelMeter::new(),
            out_meter: LevelMeter::new(),
            dsp_load: 0.0,
        };
        graph.apply_settings_inner(settings, true);
        graph.meters.publish_latency(graph.latency_samples());
        (graph, GraphChannels { events, garbage })
    }

    /// Fixed parameters.
    pub fn config(&self) -> GraphConfig {
        self.config
    }

    /// Current live settings.
    pub fn settings(&self) -> GraphSettings {
        self.settings
    }

    /// Shared meter bank (read from any thread).
    pub fn meter_bank(&self) -> Arc<MeterBank> {
        Arc::clone(&self.meters)
    }

    /// Latest meter values.
    pub fn meters(&self) -> Meters {
        self.meters.snapshot()
    }

    /// Latency of the voice path in samples (noise suppression + active chain + limiter).
    pub fn latency_samples(&self) -> usize {
        let ns = if self.ns_enabled { self.ns.latency_samples() } else { 0 };
        ns + self.fx.latency_samples() + self.limiter.latency_samples()
    }

    /// Voices currently sounding (including fade-outs and previews).
    pub fn voice_count(&self) -> usize {
        self.pool.voice_count()
    }

    /// Voices waiting because of `OverlapPolicy::Queue`.
    pub fn queued_count(&self) -> usize {
        self.pool.queued_count()
    }

    /// Current polyphony limit.
    pub fn max_polyphony(&self) -> usize {
        self.pool.max_polyphony()
    }

    /// FX state as last set (panic turns it off).
    pub fn fx_enabled(&self) -> bool {
        self.fx.enabled()
    }

    /// Apply all live settings (ramped, click-free). Clears a panic soundboard mute.
    pub fn apply_settings(&mut self, settings: &GraphSettings) {
        self.apply_settings_inner(settings, false);
    }

    fn apply_settings_inner(&mut self, s: &GraphSettings, immediate: bool) {
        let ramp = if immediate { 0 } else { self.ramp };
        self.settings = *s;
        if s.noise_suppression != self.ns_enabled {
            if s.noise_suppression {
                self.ns.reset();
            }
            self.ns.set_enabled(s.noise_suppression);
            self.ns_enabled = s.noise_suppression;
        }
        self.gate.set_mode(s.gate_mode);
        let vad = if s.vad_threshold_db.is_finite() { s.vad_threshold_db.clamp(-100.0, 0.0) } else { -45.0 };
        self.gate.set_vad_threshold_db(vad);
        self.gate.set_release_ms(s.gate_release_ms.min(10_000));
        let mic_db = if s.mic_gain_db.is_finite() { s.mic_gain_db.clamp(-60.0, 24.0) } else { 0.0 };
        self.mic_gain.set(db_to_gain(mic_db), ramp);
        self.mute.set(if s.mic_muted { 0.0 } else { 1.0 }, ramp);
        self.voice_gain.set(volume_gain(s.voice_volume_db), ramp);
        self.sb_muted = false;
        self.sb_gain.set(volume_gain(s.soundboard_volume_db), ramp);
        self.mon_gain.set(volume_gain(s.monitor_volume_db), ramp);
        self.limiter.set_ceiling_db(s.effective_ceiling_db());
    }

    /// Duck gain target while a clip plays.
    fn duck_gain(&self) -> f32 {
        let db = if self.settings.ducking_db.is_finite() { self.settings.ducking_db.abs().min(60.0) } else { 0.0 };
        db_to_gain(-db)
    }

    /// Install a voice chain built off-thread. Returns `false` if it does not fit this graph
    /// (wrong sample rate or block size); the chain is then discarded via the garbage ring.
    pub fn set_chain(&mut self, chain: Box<VoiceChain>) -> bool {
        self.fx.set_chain(chain, &mut self.outbox)
    }

    /// Voice FX on/off (crossfaded).
    pub fn set_fx_enabled(&mut self, enabled: bool) {
        self.fx.set_enabled(enabled);
    }

    /// Preset-editor audition: while on, the chain runs even with FX off, so edits are audible
    /// (crossfaded). It does not change [`AudioGraph::fx_enabled`]; turning it off returns the
    /// voice to the FX setting. Panic ends it.
    pub fn set_fx_audition(&mut self, on: bool) {
        self.fx.set_audition(on);
    }

    /// An audition is engaging the chain (see [`AudioGraph::set_fx_audition`]).
    pub fn fx_auditioning(&self) -> bool {
        self.fx.auditioning()
    }

    /// Sounder push-to-talk key state.
    pub fn set_ptt(&mut self, held: bool) {
        self.gate.set_ptt(held);
    }

    /// A/B compare: while held the voice bypasses the chain.
    pub fn set_ab_bypass(&mut self, held: bool) {
        self.fx.set_ab_bypass(held);
    }

    /// Mute the mic (ramped).
    pub fn set_mic_muted(&mut self, muted: bool) {
        self.settings.mic_muted = muted;
        self.mute.set(if muted { 0.0 } else { 1.0 }, self.ramp);
    }

    /// Set a bus volume in dB (ramped). Setting the soundboard volume clears a panic mute.
    pub fn set_volume(&mut self, target: VolumeTarget, db: f32) {
        let g = volume_gain(db);
        match target {
            VolumeTarget::Soundboard => {
                self.settings.soundboard_volume_db = db;
                self.sb_muted = false;
                self.sb_gain.set(g, self.ramp);
            }
            VolumeTarget::Voice => {
                self.settings.voice_volume_db = db;
                self.voice_gain.set(g, self.ramp);
            }
            VolumeTarget::Monitor => {
                self.settings.monitor_volume_db = db;
                self.mon_gain.set(g, self.ramp);
            }
        }
    }

    /// Change the polyphony limit (1..=[`MAX_POLYPHONY_LIMIT`]); excess voices fade out.
    pub fn set_max_polyphony(&mut self, voices: usize) {
        self.pool.set_max_polyphony(voices);
    }

    /// Start (or queue) a voice. A `Mixed` play lifts a panic soundboard mute (back to the
    /// configured soundboard volume): it is the user's next deliberate clip and must be heard.
    pub fn play(&mut self, start: VoiceStart) {
        if self.sb_muted && start.route == Route::Mixed {
            self.sb_muted = false;
            self.sb_gain.set(volume_gain(self.settings.soundboard_volume_db), self.ramp);
        }
        self.pool.play(start, &mut self.outbox);
    }

    /// Fade out one voice (or drop it from the queue).
    pub fn stop_voice(&mut self, voice_id: u64) {
        self.pool.stop_voice(voice_id, &mut self.outbox);
    }

    /// Fade out every voice and clear the queue.
    pub fn stop_all(&mut self) {
        self.pool.stop_all(false, &mut self.outbox);
    }

    /// Panic (PRD FR-5.6): stop every voice with a very short fade, clear the queue, disable
    /// voice FX (ending an audition) and mute the soundboard bus. FX stay off until
    /// `set_fx_enabled(true)`; the soundboard stays muted until the next `Mixed` [`play`],
    /// soundboard `set_volume` or `apply_settings`.
    ///
    /// [`play`]: AudioGraph::play
    pub fn panic(&mut self) {
        self.pool.stop_all(true, &mut self.outbox);
        self.fx.panic();
        self.sb_muted = true;
        let fast = sounder_dsp::util::ms_to_samples(PANIC_FADE_MS, self.config.sample_rate).max(1) as u32;
        self.sb_gain.set(0.0, fast);
    }

    /// Drop every voice immediately (engine stop). Emits `Stopped` for each.
    pub fn reset_voices(&mut self) {
        self.pool.clear(&mut self.outbox);
        self.update_clips_active();
        self.outbox.flush();
    }

    /// Soundboard bus muted by panic.
    pub fn soundboard_muted(&self) -> bool {
        self.sb_muted
    }

    fn update_clips_active(&mut self) {
        let active = self.pool.any_mixed();
        if active != self.clips_active {
            self.clips_active = active;
            self.outbox.event(GraphEvent::ClipsActive(active), true);
        }
    }

    /// Allocate per-thread DSP state (nnnoiseless' FFT cache) on the calling thread. Call once
    /// from each audio thread before steady-state processing; it does not change the output.
    pub fn prime_thread(&mut self) {
        self.ns.prime_thread();
    }

    /// Process one call's worth of audio. `virtual_out` and `monitor_out` are fully written
    /// (their lengths may differ; the graph runs for the longer one). A shorter `mic_in` is
    /// padded with silence. Long calls are processed in `block_size` chunks.
    pub fn process_block(&mut self, mic_in: &[f32], virtual_out: &mut [f32], monitor_out: &mut [f32]) {
        let total = virtual_out.len().max(monitor_out.len());
        if total == 0 {
            return;
        }
        let started = Instant::now();
        let block = self.config.block_size;
        let mut pos = 0;
        while pos < total {
            let n = block.min(total - pos);
            let end = pos + n;
            let mic = mic_in.get(pos..end.min(mic_in.len())).unwrap_or(&[]);
            let virt = virtual_out.get_mut(pos..end.min(virtual_out.len())).unwrap_or(&mut []);
            self.process_chunk(mic, virt, n);
            let mon = &self.scratch.mon[..n];
            if let Some(dst) = monitor_out.get_mut(pos..end.min(monitor_out.len())) {
                let len = dst.len();
                dst.copy_from_slice(&mon[..len]);
            }
            pos = end;
        }
        let budget = total as f32 / self.config.sample_rate as f32;
        let load = started.elapsed().as_secs_f32() / budget;
        self.dsp_load += 0.1 * (load - self.dsp_load);
        self.publish_meters();
    }

    fn publish_meters(&self) {
        self.meters.publish(&Meters {
            mic_rms_db: self.mic_meter.rms_db(),
            mic_peak_db: self.mic_meter.peak_db(),
            output_peak_db: self.out_meter.peak_db(),
            limiter_reduction_db: self.limiter.reduction_db().max(0.0),
            gate_open: self.gate.is_open(),
            active_clips: self.pool.voice_count() as u32,
            dsp_load: self.dsp_load,
        });
        self.meters.publish_latency(self.latency_samples());
    }

    /// One chunk of `n <= block_size` samples. The monitor result is left in `scratch.mon`.
    fn process_chunk(&mut self, mic: &[f32], virt_out: &mut [f32], n: usize) {
        let sr = self.config.sample_rate;
        let duck_gain = self.duck_gain();
        self.outbox.flush();
        let s = &mut self.scratch;

        // Voice input.
        let vox = &mut s.vox[..n];
        for (i, v) in vox.iter_mut().enumerate() {
            *v = mic.get(i).copied().map_or(0.0, sanitize);
        }
        self.mic_meter.update(vox, sr);
        self.mic_gain.apply(vox);
        if self.ns_enabled {
            self.ns.process(vox);
        }
        self.gate.process(vox);
        self.mute.apply(vox);

        // Soundboard bus.
        let mixed = &mut s.mixed[..n];
        let fx_bus = &mut s.fx[..n];
        let preview = &mut s.preview[..n];
        mixed.fill(0.0);
        fx_bus.fill(0.0);
        preview.fill(0.0);
        self.pool.render(&mut Buses { mixed, fx: fx_bus, preview }, &mut self.outbox);
        let gains = &mut s.gains[..n];
        self.sb_gain.fill(gains);
        for ((m, f), &g) in s.mixed[..n].iter_mut().zip(s.fx[..n].iter_mut()).zip(gains.iter()) {
            *m *= g;
            *f *= g;
        }

        // Voice chain (clips with apply_voice_fx join the voice here).
        let vox = &mut s.vox[..n];
        for (v, &f) in vox.iter_mut().zip(s.fx[..n].iter()) {
            *v += f;
        }
        self.fx.process(vox, &mut s.wet[..n], &mut s.wet_old[..n], &mut self.outbox);
        self.voice_gain.apply(vox);

        // Ducking of the voice while a (non-FX) Mixed clip plays.
        let duck_target = if self.settings.ducking_enabled && self.pool.duck_trigger() { duck_gain } else { 1.0 };
        if duck_target != 1.0 || self.duck_env != 1.0 {
            for v in vox.iter_mut() {
                let c = if duck_target < self.duck_env { self.duck_attack } else { self.duck_release };
                self.duck_env += (duck_target - self.duck_env) * c;
                if (self.duck_env - 1.0).abs() < 1e-6 {
                    self.duck_env = 1.0;
                }
                *v *= self.duck_env;
            }
        }

        // Virtual mic.
        let virt = &mut s.virt[..n];
        for ((o, &v), &m) in virt.iter_mut().zip(s.vox[..n].iter()).zip(s.mixed[..n].iter()) {
            *o = sanitize(v + m);
        }
        self.limiter.process(virt);
        self.out_meter.update(virt, sr);
        let len = virt_out.len().min(n);
        virt_out[..len].copy_from_slice(&virt[..len]);

        // Monitor.
        let (monitor_clips, monitor_voice) = (self.settings.monitor_clips, self.settings.monitor_voice);
        let mon = &mut s.mon[..n];
        for i in 0..n {
            let mut m = s.preview[i];
            if monitor_clips {
                m += s.mixed[i];
                if !monitor_voice {
                    m += s.fx[i];
                }
            }
            if monitor_voice {
                m += s.vox[i];
            }
            mon[i] = sanitize(m);
        }
        self.mon_gain.apply(mon);
        self.monitor_limiter.process(mon);

        self.update_clips_active();
    }
}
