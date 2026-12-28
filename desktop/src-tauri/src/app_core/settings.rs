//! `update_settings`: persist the new document and apply what changed live.

use std::sync::atomic::Ordering;

use sounder_engine::VolumeTarget;
use sounder_model::{AppState, Settings, ToastLevel};

use super::AppCore;
use crate::settings_apply::{SettingsDiff, sanitize};

impl AppCore {
    /// Replace the settings document. Invalid values are clamped; a failed save is reported but
    /// the new settings still apply. Returns the resulting app state.
    pub fn update_settings(&self, new: Settings) -> AppState {
        let new = sanitize(new);
        let old = self.settings();
        let diff = SettingsDiff::between(&old, &new);
        *self.settings.write() = new.clone();
        self.save_dirty.store(false, Ordering::SeqCst);
        if let Err(e) = self.library.save_settings(&new) {
            self.save_dirty.store(true, Ordering::SeqCst);
            self.toast(ToastLevel::Error, format!("Could not save settings: {e}"));
        }
        self.apply_diff(&old, &new, diff);
        self.emit_state();
        self.app_state()
    }

    fn apply_diff(&self, old: &Settings, new: &Settings, diff: SettingsDiff) {
        if diff.audio && needs_engine_apply(old, new) {
            self.apply_audio_settings();
        }
        if diff.mic_muted {
            self.engine.set_mic_muted(new.audio.mic_muted);
        }
        if diff.volumes {
            self.engine.set_volume(VolumeTarget::Soundboard, new.audio.soundboard_volume_db);
            self.engine.set_volume(VolumeTarget::Voice, new.audio.voice_volume_db);
            self.engine.set_volume(VolumeTarget::Monitor, new.audio.monitor_volume_db);
        }
        if diff.polyphony {
            self.engine.set_max_polyphony(new.playback.max_polyphony as usize);
        }
        if diff.preset {
            let id = new.voice.active_preset_id.clone();
            if let Err(e) = self.set_active_preset(&id) {
                self.toast(ToastLevel::Warning, format!("Could not apply the voice preset: {e}"));
                let previous = old.voice.active_preset_id.clone();
                self.mutate_settings(|s| s.voice.active_preset_id = previous);
            }
        }
        if diff.fx_enabled {
            self.end_audition();
            self.engine.set_fx_enabled(new.voice.fx_enabled);
            self.sink.fx_changed(new.voice.fx_enabled);
        }
        if diff.hotkeys {
            if old.hotkeys.auto_press_game_ptt != new.hotkeys.auto_press_game_ptt {
                self.release_auto_ptt();
                self.auto_ptt_warned.store(false, Ordering::SeqCst);
            }
            self.refresh_hotkeys();
        }
        if diff.pinned_profile || diff.visibility {
            self.evaluate_profile(self.platform.foreground_process());
        }
        if diff.visibility {
            self.visibility_changed();
        } else if diff.deck_pages {
            self.broadcast_snapshot();
        }
        if diff.agents {
            self.spawn_agent_refresh();
        }
        if (diff.deck_enabled || diff.deck_restart)
            && let Some(me) = self.arc()
        {
            self.rt.spawn(async move { me.deck_reconcile().await });
        }
        self.push_deck_state();
    }
}

/// Whether the audio change goes beyond what the dedicated setters apply (mute, bus volumes),
/// i.e. the engine must re-read its settings (devices, gate, NS, ducking, limiter, buffer…).
pub(super) fn needs_engine_apply(old: &Settings, new: &Settings) -> bool {
    let mut a = old.audio.clone();
    let b = &new.audio;
    a.mic_muted = b.mic_muted;
    a.soundboard_volume_db = b.soundboard_volume_db;
    a.voice_volume_db = b.voice_volume_db;
    a.monitor_volume_db = b.monitor_volume_db;
    a != *b
}
