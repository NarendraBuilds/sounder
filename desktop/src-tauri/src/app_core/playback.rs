//! Clip playback shared by every trigger (UI, hotkeys, macros, deck) and the macro target.

use std::time::Instant;

use sounder_engine::{PlayRequest, Route, VolumeTarget};
use sounder_model::deck::ServerMsg;
use sounder_model::{ClipId, OverlapPolicy, PlayOutcome, PlaybackMode, PlaybackState, ToastLevel};
use sounder_server::PressedClip;

use super::{AppCore, CoreError, CoreResult};
use crate::hotkeys::macros::MacroTarget;
use crate::playback::{Origin, PressDecision, blocked_reason, decide_press};

impl AppCore {
    /// Spam-guard admission at `now`.
    fn admit_at(&self, now: Instant) -> Result<Instant, u32> {
        let cfg = self.settings.read().playback.spam_guard.clone();
        self.spam.lock().try_admit(&cfg, now)
    }

    fn refund(&self, admitted: Option<Instant>) {
        if let Some(at) = admitted {
            self.spam.lock().refund(at);
        }
    }

    /// Undo a hold started by a press whose play failed.
    fn abandon_hold(&self, clip_id: &str) {
        let mut holds = self.holds.lock();
        if let Some(h) = holds.clips.get_mut(clip_id) {
            h.held = false;
            if h.voices.is_empty() {
                holds.clips.remove(clip_id);
            }
        }
    }

    /// Play a clip through the virtual mic, honouring visibility, playback mode and the spam
    /// guard.
    pub fn play(&self, clip_id: &str, origin: Origin) -> CoreResult<PlayOutcome> {
        self.play_at(clip_id, origin, Instant::now())
    }

    /// [`AppCore::play`] for a press made at `pressed_at` (callers that queue work capture the
    /// time on arrival, so a release handled before this runs still cancels a hold-to-play).
    pub fn play_at(&self, clip_id: &str, origin: Origin, pressed_at: Instant) -> CoreResult<PlayOutcome> {
        let clip = self.library.get_clip(clip_id)?.ok_or_else(|| CoreError::NotFound("Clip not found".into()))?;
        if let Some(reason) = blocked_reason(&clip, &self.visibility()) {
            return Ok(PlayOutcome::Blocked { reason });
        }
        let mode = clip.settings.playback_mode;
        let decision = decide_press(mode, self.engine.is_clip_playing(clip_id));
        if decision == PressDecision::StopToggle {
            self.stop_clip(clip_id);
            return Ok(PlayOutcome::Stopped);
        }
        let admitted = if origin.guarded() {
            match self.admit_at(Instant::now()) {
                Ok(at) => Some(at),
                Err(retry_after_ms) => return Ok(PlayOutcome::RateLimited { retry_after_ms }),
            }
        } else {
            None
        };
        let hold = mode == PlaybackMode::HoldToPlay;
        if hold && !self.holds.lock().begin(clip_id, pressed_at) {
            // Released before the press got here: a tap shorter than our processing time.
            self.refund(admitted);
            return Ok(PlayOutcome::Stopped);
        }
        let samples = match self.library.playback_buffer(clip_id) {
            Ok(s) => s,
            Err(e) => {
                self.refund(admitted);
                if hold {
                    self.abandon_hold(clip_id);
                }
                return Err(CoreError::Failed(format!("Could not load '{}': {e}", clip.name)));
            }
        };
        if decision == PressDecision::Restart {
            self.engine.stop_clip(clip_id);
            if let Some(h) = self.holds.lock().clips.get_mut(clip_id) {
                h.voices.clear();
            }
        }
        let queued = clip.settings.overlap == OverlapPolicy::Queue
            && self.engine.playing_clips().iter().any(|c| c != clip_id);
        let request = PlayRequest {
            clip_id: clip_id.to_string(),
            samples,
            gain_db: 0.0,
            looped: mode == PlaybackMode::Loop,
            overlap: clip.settings.overlap,
            route: Route::Mixed,
            apply_voice_fx: clip.settings.apply_voice_fx,
        };
        match self.engine.play(request) {
            Ok(voice_id) => {
                match self.library.record_play(clip_id) {
                    Ok(()) => self.note_play(clip_id, clip.play_count == 0),
                    Err(e) => tracing::debug!("record_play {clip_id}: {e}"),
                }
                if hold {
                    let stop_now = {
                        let mut holds = self.holds.lock();
                        match holds.clips.get_mut(clip_id) {
                            Some(h) if h.held => {
                                h.voices.push(voice_id);
                                false
                            }
                            _ => true,
                        }
                    };
                    if stop_now {
                        self.engine.stop_voice(voice_id);
                    }
                }
                Ok(if queued { PlayOutcome::Queued } else { PlayOutcome::Started { voice_id } })
            }
            Err(e) => {
                self.refund(admitted);
                if hold {
                    self.abandon_hold(clip_id);
                }
                Err(CoreError::Failed(format!("Could not play '{}': {e}", clip.name)))
            }
        }
    }

    /// The trigger of a clip was released: stops hold-to-play voices.
    pub fn release_clip(&self, clip_id: &str) {
        let voices = {
            let mut holds = self.holds.lock();
            match holds.clips.remove(clip_id) {
                Some(h) => h.voices,
                None => {
                    holds.note_early_release(clip_id, Instant::now());
                    return;
                }
            }
        };
        for v in voices {
            self.engine.stop_voice(v);
        }
    }

    /// Release the hold-to-play clips a disconnected deck still pressed. Unlike
    /// [`AppCore::release_clip`], a clip that is not held is left alone (no early release is
    /// noted for a press that may come from another trigger), and so is a hold that a newer
    /// press (another deck connection, a hotkey) restarted after the dropped one was handled.
    pub(super) fn release_held_clips(&self, pressed: &[PressedClip]) {
        for clip in pressed {
            let ours = self
                .holds
                .lock()
                .clips
                .get(&clip.clip_id)
                .is_some_and(|h| h.held && h.pressed_at.is_none_or(|at| at <= clip.handled_at));
            if ours {
                self.release_clip(&clip.clip_id);
            }
        }
    }

    /// Audition a clip in the monitor only (never rate-limited, never reaches the virtual mic).
    pub fn preview_clip(&self, clip_id: &str) -> CoreResult<()> {
        let clip = self.library.get_clip(clip_id)?.ok_or_else(|| CoreError::NotFound("Clip not found".into()))?;
        let samples = self
            .library
            .playback_buffer(clip_id)
            .map_err(|e| CoreError::Failed(format!("Could not load '{}': {e}", clip.name)))?;
        if let Some(previous) = self.preview_voice.lock().take() {
            self.engine.stop_voice(previous);
        }
        let request = PlayRequest {
            clip_id: clip_id.to_string(),
            samples,
            gain_db: 0.0,
            looped: false,
            overlap: OverlapPolicy::Overlap,
            route: Route::MonitorOnly,
            apply_voice_fx: false,
        };
        let voice = self.engine.play(request).map_err(|e| CoreError::Failed(format!("Could not preview: {e}")))?;
        *self.preview_voice.lock() = Some(voice);
        Ok(())
    }

    /// Stop every voice of a clip.
    pub fn stop_clip(&self, clip_id: &str) {
        self.engine.stop_clip(clip_id);
        self.holds.lock().clips.remove(clip_id);
    }

    /// A random visible clip of a collection (what a `PlayRandom` step plays).
    pub fn random_clip(&self, collection_id: &str) -> CoreResult<ClipId> {
        let mut ids = self.library.collection_clip_ids(&collection_id.to_string(), &self.visibility())?;
        if ids.is_empty() {
            return Err(CoreError::Invalid("That collection has no playable clips.".into()));
        }
        let index = (uuid::Uuid::new_v4().as_u128() % ids.len() as u128) as usize;
        Ok(ids.swap_remove(index))
    }

    /// Forget a voice that ended.
    pub(super) fn voice_stopped(&self, clip_id: &str, voice_id: u64) {
        let mut holds = self.holds.lock();
        if let Some(h) = holds.clips.get_mut(clip_id) {
            h.voices.retain(|v| *v != voice_id);
            if h.voices.is_empty() && !h.held {
                holds.clips.remove(clip_id);
            }
        }
        drop(holds);
        let mut preview = self.preview_voice.lock();
        if *preview == Some(voice_id) {
            *preview = None;
        }
    }

    /// Report a non-started play to the user (hotkeys and macros have no other feedback).
    fn report_play(&self, outcome: CoreResult<PlayOutcome>) {
        match outcome {
            Ok(PlayOutcome::RateLimited { retry_after_ms }) => self.rate_limited(retry_after_ms),
            Ok(PlayOutcome::Blocked { reason }) => self.toast(ToastLevel::Warning, reason),
            Ok(_) => {}
            Err(e) => self.toast(ToastLevel::Error, e.to_string()),
        }
    }

    /// Handle an engine playback event: forward to the UI and decks, forget ended voices.
    pub fn on_playback_event(&self, ev: sounder_model::PlaybackEvent) {
        if ev.state == PlaybackState::Stopped {
            self.voice_stopped(&ev.clip_id, ev.voice_id);
        }
        crate::events::emit(&*self.sink, crate::events::EV_PLAYBACK, &ev);
        if self.deck_running() {
            self.deck_broadcast(&ServerMsg::Playback {
                clip_id: ev.clip_id,
                state: ev.state,
                pos_ms: ev.pos_ms,
                dur_ms: ev.dur_ms,
            });
        }
    }
}

fn origin_for(guarded: bool) -> Origin {
    if guarded { Origin::Hotkey } else { Origin::Macro }
}

impl MacroTarget for AppCore {
    fn play_clip(&self, clip_id: &str, guarded: bool) {
        let outcome = self.play(clip_id, origin_for(guarded));
        self.report_play(outcome);
    }

    fn stop_clip(&self, clip_id: &str) {
        AppCore::stop_clip(self, clip_id);
    }

    fn play_random(&self, collection_id: &str, guarded: bool) -> Option<String> {
        match self.random_clip(collection_id) {
            Ok(clip_id) => {
                let outcome = self.play(&clip_id, origin_for(guarded));
                self.report_play(outcome);
                Some(clip_id)
            }
            Err(e) => {
                self.report_play(Err(e));
                None
            }
        }
    }

    fn stop_all_clips(&self) {
        self.stop_all_voices();
    }

    fn set_preset(&self, preset_id: &str) {
        if let Err(e) = self.set_active_preset(preset_id) {
            self.toast(ToastLevel::Error, e.to_string());
        }
    }

    fn toggle_fx(&self) {
        AppCore::toggle_fx(self);
    }

    fn set_fx(&self, enabled: bool) {
        self.set_fx_enabled(enabled);
    }

    fn toggle_mic_mute(&self) {
        AppCore::toggle_mic_mute(self);
    }

    fn set_soundboard_volume(&self, db: f32) {
        self.set_volume(VolumeTarget::Soundboard, db);
    }

    fn adjust_soundboard_volume(&self, delta_db: f32) {
        if !delta_db.is_finite() {
            return;
        }
        let current = self.settings.read().audio.soundboard_volume_db;
        self.set_volume(VolumeTarget::Soundboard, current + delta_db);
    }

    fn switch_deck_page(&self, page_id: &str) {
        self.deck_broadcast(&ServerMsg::ShowPage { page_id: page_id.to_string() });
    }

    fn admit(&self) -> Result<(), u32> {
        self.admit_at(Instant::now()).map(|_| ())
    }

    fn rate_limited(&self, retry_after_ms: u32) {
        let secs = retry_after_ms.div_ceil(1000).max(1);
        self.toast(ToastLevel::Info, format!("Slow down: clips are rate-limited. Try again in {secs} s."));
    }
}
