//! Hotkeys: the [`HotkeyHandler`] the hotkey runtime calls, and the hotkey commands
//! (save with OS probe, delete, conflict check, suspend).

use std::sync::Arc;
use std::sync::atomic::Ordering;

use sounder_model::{ConflictKind, Hotkey, HotkeyConflict, MacroStep, ToastLevel};

use super::{AppCore, CoreError, CoreResult, MacroRun};
use crate::conflicts::{check_conflicts, probe_targets};
use crate::hotkeys::HotkeyHandler;
use crate::hotkeys::bindings::SystemAction;
use crate::hotkeys::macros::{StartedClips, has_play_steps, played_clip_ids, run_macro};
use crate::hotkeys::validate::normalize_hotkey;

impl AppCore {
    /// Rebuild the live bindings from the library, the built-in shortcuts and the active
    /// profile.
    pub fn refresh_hotkeys(&self) {
        let list = self.library.hotkeys().unwrap_or_else(|e| {
            tracing::warn!("could not load hotkeys: {e}");
            Vec::new()
        });
        let system = self.settings.read().hotkeys.clone();
        let active = self.active_profile_id();
        self.hotkeys.refresh(&list, &system, &active);
    }

    /// Validate, probe and save a hotkey. Rejects when the OS refuses the shortcut.
    pub async fn save_hotkey(&self, hotkey: Hotkey) -> CoreResult<Hotkey> {
        let mac = self.hotkeys.is_mac();
        let hotkey = normalize_hotkey(hotkey, mac).map_err(CoreError::Invalid)?;
        if hotkey.enabled {
            for accel in probe_targets(&hotkey.trigger, mac) {
                if let Err(e) = self.hotkeys.probe(&accel).await {
                    return Err(CoreError::Invalid(format!("The OS refused '{accel}': {e}")));
                }
            }
        }
        let saved = self.run_blocking(move |core| core.library.save_hotkey(&hotkey)).await??;
        self.refresh_hotkeys();
        Ok(saved)
    }

    /// Delete a hotkey.
    pub fn delete_hotkey(&self, hotkey_id: &str) -> CoreResult<()> {
        self.library.delete_hotkey(&hotkey_id.to_string())?;
        self.refresh_hotkeys();
        Ok(())
    }

    /// Conflicts of a (possibly unsaved) hotkey, including whether the OS would refuse it.
    pub async fn check_hotkey_conflicts(&self, hotkey: Hotkey) -> CoreResult<Vec<HotkeyConflict>> {
        let mac = self.hotkeys.is_mac();
        let all = self.library.hotkeys()?;
        let profiles = self.profiles.read().clone();
        let system = self.settings.read().hotkeys.clone();
        let mut out = check_conflicts(&hotkey, &all, &profiles, &system, mac);
        for accel in probe_targets(&hotkey.trigger, mac) {
            if let Err(e) = self.hotkeys.probe(&accel).await {
                out.push(HotkeyConflict {
                    kind: ConflictKind::Unavailable,
                    message: format!("{accel} is already used by another app ({e})."),
                    hotkey_id: None,
                });
            }
        }
        Ok(out)
    }

    /// Suspend global shortcuts while the UI records one.
    pub fn set_hotkeys_suspended(&self, suspended: bool) {
        self.hotkeys.set_suspended(suspended);
    }

    /// A released macro run (`seq`) finished: which of its clips (`clips` = its `PlayClip` ids,
    /// `picked` = its `PlayRandom` picks) to release now.
    ///
    /// If the hotkey was pressed again and is still held, the newer run's release takes over this
    /// run's picks (its `PlayClip` ids are the same), so a late pick is never orphaned.
    pub(super) fn finish_macro_run(&self, hotkey_id: &str, seq: u64, clips: Vec<String>, picked: Vec<String>) -> Vec<String> {
        let mut runs = self.macro_runs.lock();
        match runs.get(hotkey_id) {
            Some(latest) if latest.seq == seq => {
                runs.remove(hotkey_id);
            }
            Some(latest) if latest.task.is_some() => {
                let mut newer = latest.started.lock();
                for clip in picked {
                    if !newer.contains(&clip) {
                        newer.push(clip);
                    }
                }
                return Vec::new();
            }
            // The newer press was released too (or the run is gone): nothing holds these clips.
            _ => {}
        }
        clips.into_iter().chain(picked).collect()
    }
}

impl HotkeyHandler for AppCore {
    fn system_action(&self, action: SystemAction, pressed: bool) {
        match action {
            SystemAction::PushToTalk => self.set_ptt(pressed),
            SystemAction::AbCompare => self.set_ab_bypass(pressed),
            _ if !pressed => {}
            SystemAction::Panic => self.panic(),
            SystemAction::ToggleFx => self.toggle_fx(),
            SystemAction::StopAll => self.stop_all(),
            SystemAction::ToggleMicMute => self.toggle_mic_mute(),
        }
    }

    fn macro_pressed(&self, hotkey_id: &str, name: &str, steps: Arc<Vec<MacroStep>>) {
        let Some(me) = self.arc() else { return };
        let token = self.macros.token();
        let label = format!("{hotkey_id} ({name})");
        let started = StartedClips::default();
        let picks = started.clone();
        let task = self.rt.spawn(async move {
            let outcome = run_macro(me, steps, token, picks).await;
            tracing::debug!("macro {label}: {outcome:?}");
        });
        let seq = self.macro_seq.fetch_add(1, Ordering::SeqCst) + 1;
        self.macro_runs.lock().insert(hotkey_id.to_string(), MacroRun { seq, task: Some(task), started });
    }

    fn macro_released(&self, hotkey_id: &str, steps: &[MacroStep]) {
        if !has_play_steps(steps) {
            return;
        }
        let clips = played_clip_ids(steps);
        let (picked, pending) = match self.macro_runs.lock().get_mut(hotkey_id) {
            Some(run) => (run.started.lock().clone(), run.task.take().map(|t| (run.seq, t, run.started.clone()))),
            None => (Vec::new(), None),
        };
        for clip_id in clips.iter().chain(&picked) {
            self.release_clip(clip_id);
        }
        // Plays still in flight (a `PlayRandom` may not have picked yet) start after this
        // release; release them once the run is done.
        let (Some((seq, task, started)), Some(me)) = (pending, self.arc()) else { return };
        let hotkey_id = hotkey_id.to_string();
        self.rt.spawn(async move {
            let _ = task.await;
            let picked = started.lock().clone();
            let release = me.finish_macro_run(&hotkey_id, seq, clips, picked);
            if !release.is_empty() {
                let _ = tokio::task::spawn_blocking(move || {
                    for clip_id in &release {
                        me.release_clip(clip_id);
                    }
                })
                .await;
            }
        });
    }

    fn notify(&self, level: ToastLevel, message: String) {
        self.toast(level, message);
    }
}
