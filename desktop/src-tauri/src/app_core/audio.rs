//! Engine control: start/restart, live parameters, voice presets, panic.

use std::sync::atomic::Ordering;

use sounder_engine::{EngineError, VolumeTarget};
use sounder_model::{AudioDevices, ChainSpec, EngineStatus, Preset, ToastLevel, VoiceSettings};

use super::{AppCore, CoreError, CoreResult};
use crate::settings_apply::clamp_volume;

impl AppCore {
    /// Enumerate audio devices.
    pub fn list_devices(&self) -> AudioDevices {
        self.engine.list_devices()
    }

    /// Current engine status (as last reported).
    pub fn engine_status(&self) -> EngineStatus {
        self.engine_status.read().clone()
    }

    /// Open the devices from settings and start streaming. Failures are reported in the
    /// returned status (`last_error`) and as a toast; they never abort the app.
    pub fn start_engine(&self) -> EngineStatus {
        let audio = self.settings.read().audio.clone();
        let result = self.engine.start(&audio);
        self.after_start(result)
    }

    /// Stop and start the engine again (`restart_audio`).
    pub fn restart_audio(&self) -> EngineStatus {
        self.engine.stop();
        self.start_engine()
    }

    fn after_start(&self, result: Result<EngineStatus, EngineError>) -> EngineStatus {
        let status = match result {
            Ok(status) => {
                *self.engine_status.write() = status;
                self.apply_live_params();
                self.engine_status()
            }
            Err(e) => {
                let mut status = self.engine.status();
                status.running = false;
                status.last_error = Some(e.to_string());
                *self.engine_status.write() = status.clone();
                self.toast(ToastLevel::Warning, format!("Audio engine: {e}"));
                status
            }
        };
        self.emit_state();
        status
    }

    /// Push every live parameter (polyphony, mute, volumes, FX, preset chain) to the engine.
    pub fn apply_live_params(&self) {
        let s = self.settings();
        self.engine.set_max_polyphony(s.playback.max_polyphony as usize);
        self.engine.set_mic_muted(s.audio.mic_muted);
        self.engine.set_volume(VolumeTarget::Soundboard, s.audio.soundboard_volume_db);
        self.engine.set_volume(VolumeTarget::Voice, s.audio.voice_volume_db);
        self.engine.set_volume(VolumeTarget::Monitor, s.audio.monitor_volume_db);
        self.engine.set_fx_enabled(s.voice.fx_enabled);
        self.auditioning.store(false, Ordering::SeqCst);
        self.engine.set_fx_audition(false);
        if let Err(e) = self.apply_preset_chain(&s.voice.active_preset_id) {
            let fallback = VoiceSettings::default().active_preset_id;
            tracing::warn!("active preset {}: {e}; falling back to {fallback}", s.voice.active_preset_id);
            if fallback != s.voice.active_preset_id && self.apply_preset_chain(&fallback).is_ok() {
                self.mutate_settings(|st| st.voice.active_preset_id = fallback);
                self.toast(ToastLevel::Warning, "The active voice preset is missing; switched to the default preset.");
            }
        }
    }

    /// Apply audio settings to the engine: live when running, else (re)start it.
    pub(super) fn apply_audio_settings(&self) {
        let running = self.engine_status.read().running;
        if !running {
            self.start_engine();
            return;
        }
        let audio = self.settings.read().audio.clone();
        match self.engine.apply_settings(&audio) {
            Ok(status) => {
                let latency = self.engine_status.read().chain_latency_ms;
                let mut status = status;
                if status.chain_latency_ms == 0.0 {
                    status.chain_latency_ms = latency;
                }
                *self.engine_status.write() = status;
            }
            Err(e) => {
                self.engine_status.write().last_error = Some(e.to_string());
                self.toast(ToastLevel::Warning, format!("Could not apply audio settings: {e}"));
            }
        }
        self.emit_state();
    }

    fn find_preset(&self, id: &str) -> CoreResult<Preset> {
        self.library.get_preset(id)?.ok_or_else(|| CoreError::NotFound(format!("Voice preset '{id}' not found")))
    }

    /// Build and swap in the chain of preset `id`; returns its latency.
    fn apply_preset_chain(&self, id: &str) -> CoreResult<f32> {
        let preset = self.find_preset(id)?;
        self.apply_chain(&preset.chain)
    }

    fn apply_chain(&self, chain: &ChainSpec) -> CoreResult<f32> {
        let latency = self.engine.set_voice_chain(chain).map_err(|e| CoreError::Invalid(e.to_string()))?;
        self.engine_status.write().chain_latency_ms = latency;
        Ok(latency)
    }

    /// Enable or disable voice effects. An explicit FX change ends a preset-editor audition, so
    /// "FX off" (UI, tray, hotkey, deck) always means teammates hear the clean voice.
    pub fn set_fx_enabled(&self, enabled: bool) {
        self.end_audition();
        self.engine.set_fx_enabled(enabled);
        self.mutate_settings(|s| s.voice.fx_enabled = enabled);
        self.sink.fx_changed(enabled);
        self.emit_state();
        self.push_deck_state();
    }

    /// Toggle voice effects.
    pub fn toggle_fx(&self) {
        let enabled = !self.settings.read().voice.fx_enabled;
        self.set_fx_enabled(enabled);
    }

    /// Mute or unmute the microphone.
    pub fn set_mic_muted(&self, muted: bool) {
        self.engine.set_mic_muted(muted);
        self.mutate_settings(|s| s.audio.mic_muted = muted);
        self.emit_state();
        self.push_deck_state();
    }

    /// Toggle the microphone mute.
    pub fn toggle_mic_mute(&self) {
        let muted = !self.settings.read().audio.mic_muted;
        self.set_mic_muted(muted);
    }

    /// Set a bus volume (clamped to the supported range).
    pub fn set_volume(&self, target: VolumeTarget, db: f32) {
        let db = clamp_volume(db);
        self.engine.set_volume(target, db);
        self.mutate_settings(|s| match target {
            VolumeTarget::Soundboard => s.audio.soundboard_volume_db = db,
            VolumeTarget::Voice => s.audio.voice_volume_db = db,
            VolumeTarget::Monitor => s.audio.monitor_volume_db = db,
        });
        self.emit_state();
        self.push_deck_state();
    }

    /// Sounder push-to-talk (UI button or hotkey).
    pub fn set_ptt(&self, held: bool) {
        self.engine.set_ptt(held);
    }

    /// Hold to hear the dry voice.
    pub fn set_ab_bypass(&self, held: bool) {
        self.engine.set_ab_bypass(held);
    }

    /// Switch the active voice preset (ends a preset-editor audition).
    pub fn set_active_preset(&self, id: &str) -> CoreResult<()> {
        self.apply_preset_chain(id)?;
        self.auditioning.store(false, Ordering::SeqCst);
        self.engine.set_fx_audition(false);
        self.mutate_settings(|s| s.voice.active_preset_id = id.to_string());
        self.emit_state();
        self.push_deck_state();
        Ok(())
    }

    /// Audition an unsaved chain (`None` reverts to the active preset). Returns its latency.
    ///
    /// The auditioned chain is heard even while voice FX are off; ending the audition goes
    /// back to the saved FX setting (which the audition never changes).
    pub fn audition_chain(&self, chain: Option<ChainSpec>) -> CoreResult<f32> {
        let latency = match chain {
            Some(chain) => {
                let latency = self.apply_chain(&chain)?;
                self.auditioning.store(true, Ordering::SeqCst);
                self.engine.set_fx_audition(true);
                latency
            }
            None => {
                self.auditioning.store(false, Ordering::SeqCst);
                self.engine.set_fx_audition(false);
                let id = self.settings.read().voice.active_preset_id.clone();
                self.apply_preset_chain(&id)?
            }
        };
        self.emit_state();
        Ok(latency)
    }

    /// End a running preset-editor audition: the active preset's chain and the saved FX setting
    /// apply again. No-op when nothing is being auditioned.
    pub fn end_audition(&self) {
        if !self.auditioning.swap(false, Ordering::SeqCst) {
            return;
        }
        self.engine.set_fx_audition(false);
        let id = self.settings.read().voice.active_preset_id.clone();
        if let Err(e) = self.apply_preset_chain(&id) {
            tracing::warn!("could not restore preset {id} after an audition: {e}");
        }
    }

    /// True while the preset editor is auditioning a chain.
    pub fn auditioning(&self) -> bool {
        self.auditioning.load(Ordering::SeqCst)
    }

    /// Create or update a user preset; re-applies it when it is the active one.
    pub fn save_preset(&self, preset: Preset) -> CoreResult<Preset> {
        if !preset.id.is_empty() && self.find_preset(&preset.id).is_ok_and(|p| p.builtin) {
            return Err(CoreError::Invalid("Built-in presets cannot be changed. Save a copy instead.".into()));
        }
        let saved = self.library.save_preset(&preset)?;
        if saved.id == self.settings.read().voice.active_preset_id
            && let Err(e) = self.apply_chain(&saved.chain)
        {
            self.toast(ToastLevel::Warning, format!("The preset was saved but could not be applied: {e}"));
        }
        self.emit_state();
        self.push_deck_state();
        Ok(saved)
    }

    /// Delete a user preset; falls back to the default preset when it was active.
    pub fn delete_preset(&self, id: &str) -> CoreResult<()> {
        let preset = self.find_preset(id)?;
        if preset.builtin {
            return Err(CoreError::Invalid("Built-in presets cannot be deleted.".into()));
        }
        self.library.delete_preset(&id.to_string())?;
        if self.settings.read().voice.active_preset_id == id {
            let fallback = VoiceSettings::default().active_preset_id;
            if let Err(e) = self.set_active_preset(&fallback) {
                tracing::warn!("could not switch to the default preset: {e}");
            }
        }
        self.push_deck_state();
        Ok(())
    }

    /// Panic (PRD FR-5.6): cancel macros, stop every voice, bypass FX (ending any audition),
    /// mute clips until the next one is played, release auto-PTT.
    pub fn panic(&self) {
        self.macros.cancel_all();
        self.engine.panic();
        self.holds.lock().clear();
        *self.preview_voice.lock() = None;
        self.release_auto_ptt();
        self.end_audition();
        self.engine.set_fx_enabled(false);
        if self.settings.read().voice.fx_enabled {
            self.mutate_settings(|s| s.voice.fx_enabled = false);
        }
        self.sink.fx_changed(false);
        self.emit_state();
        self.push_deck_state();
        tracing::info!("panic");
    }

    /// Stop every clip and cancel running macros.
    pub fn stop_all(&self) {
        self.macros.cancel_all();
        self.stop_all_voices();
    }

    /// Stop every clip voice (macros keep running).
    pub(super) fn stop_all_voices(&self) {
        self.engine.stop_all();
        self.holds.lock().clear();
        *self.preview_voice.lock() = None;
    }

    /// The engine reported a new status (device lost/recovered, xruns…).
    pub fn on_engine_status(&self, mut status: EngineStatus) {
        let previous_error = {
            let mut current = self.engine_status.write();
            if status.chain_latency_ms == 0.0 {
                status.chain_latency_ms = current.chain_latency_ms;
            }
            let previous = current.last_error.clone();
            *current = status.clone();
            previous
        };
        if let Some(error) = status.last_error.as_deref()
            && previous_error.as_deref() != Some(error)
        {
            self.toast(ToastLevel::Warning, format!("Audio: {error}"));
        }
        self.emit_state();
    }

    /// Audio devices were added or removed: push the new list to the UI.
    ///
    /// Enumerating endpoints can be slow (WASAPI activates each one, Bluetooth may still be
    /// connecting), so it runs on a blocking thread instead of the engine-event pump, which also
    /// drives auto-PTT presses and releases.
    pub fn on_devices_changed(&self) {
        tracing::info!("audio devices changed");
        self.emit_state();
        let Some(me) = self.arc() else { return };
        self.rt.spawn_blocking(move || {
            crate::events::emit(&*me.sink, crate::events::EV_DEVICES, &me.list_devices());
        });
    }

    /// Latest mic gate state (from the meter pump).
    pub fn gate_open(&self) -> bool {
        self.gate_open.load(Ordering::SeqCst)
    }

    /// Record the gate state; returns true when it changed.
    pub fn set_gate_open(&self, open: bool) -> bool {
        self.gate_open.swap(open, Ordering::SeqCst) != open
    }
}
