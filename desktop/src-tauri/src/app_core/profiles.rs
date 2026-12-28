//! Game profiles (PRD FR-5.5): active-profile resolution and switching, pinning, visibility and
//! the auto-press of the game's push-to-talk key.

use std::sync::atomic::Ordering;

use sounder_model::deck::ServerMsg;
use sounder_model::{AppState, Profile, ProfileId, ToastLevel, Visibility};

use super::{AppCore, CoreError, CoreResult};
use crate::events::{EV_LIBRARY_CHANGED, LibraryChanged, emit};
use crate::playback::visibility_for;
use crate::profiles::{find, resolve_profile};

impl AppCore {
    /// The active profile (None only if the profile list is empty).
    pub fn active_profile(&self) -> Option<Profile> {
        let id = self.active_profile.read().clone();
        find(&self.profiles.read(), &id).cloned()
    }

    /// Id of the active profile.
    pub fn active_profile_id(&self) -> ProfileId {
        self.active_profile.read().clone()
    }

    /// What may be shown and played under the settings and the active profile.
    pub fn visibility(&self) -> Visibility {
        let lib = self.settings.read().library.clone();
        visibility_for(&lib, self.active_profile().as_ref())
    }

    /// Reload profiles from the library. An edit (or delete) of the active profile can change
    /// what is visible (competitive on/off) or the deck header (name) without a profile switch;
    /// the UI and decks are refreshed then. Whichever caller reloads first does it, once.
    pub fn reload_profiles(&self) {
        let _switching = self.profile_switch.lock();
        let list = match self.library.profiles() {
            Ok(list) => list,
            Err(e) => {
                tracing::warn!("could not load profiles: {e}");
                return;
            }
        };
        let before = self.active_profile();
        *self.profiles.write() = list;
        let after = self.active_profile();
        let lib = self.settings.read().library.clone();
        if visibility_for(&lib, before.as_ref()) != visibility_for(&lib, after.as_ref()) {
            self.visibility_changed();
        }
        let header = |p: &Option<Profile>| p.as_ref().map(|p| (p.id.clone(), p.name.clone()));
        if header(&before) != header(&after) {
            self.push_deck_state();
        }
    }

    /// Re-resolve the active profile given the foreground executable (None = unknown).
    pub fn evaluate_profile(&self, foreground: Option<String>) {
        let _switching = self.profile_switch.lock();
        let pinned = self.settings.read().ui.pinned_profile_id.clone();
        let current = self.active_profile_id();
        let resolution = {
            let profiles = self.profiles.read();
            resolve_profile(&profiles, pinned.as_deref(), foreground.as_deref(), &current, self.own_exe.as_deref())
        };
        let auto_changed = self.profile_auto.swap(resolution.auto, Ordering::SeqCst) != resolution.auto;
        if resolution.profile_id == current {
            if auto_changed {
                self.emit_state();
            }
            return;
        }
        let from = self.active_profile();
        *self.active_profile.write() = resolution.profile_id;
        self.profile_switched(from);
    }

    fn profile_switched(&self, from: Option<Profile>) {
        let Some(to) = self.active_profile() else { return };
        tracing::info!("profile: {} -> {}", from.as_ref().map_or("-", |p| p.name.as_str()), to.name);
        if let Some(preset) = to.preset_id.as_deref()
            && preset != self.settings.read().voice.active_preset_id
            && let Err(e) = self.set_active_preset(preset)
        {
            tracing::warn!("profile {}: preset {preset}: {e}", to.id);
        }
        if to.competitive {
            self.release_auto_ptt();
        }
        self.refresh_hotkeys();
        let lib = self.settings.read().library.clone();
        if visibility_for(&lib, from.as_ref()) != visibility_for(&lib, Some(&to)) {
            self.visibility_changed();
        }
        if let Some(page_id) = to.deck_page_id.clone() {
            self.deck_broadcast(&ServerMsg::ShowPage { page_id });
        }
        self.emit_state();
        self.push_deck_state();
    }

    /// What is visible changed: the UI re-queries and decks get a fresh snapshot.
    pub(super) fn visibility_changed(&self) {
        emit(&*self.sink, EV_LIBRARY_CHANGED, &LibraryChanged { version: self.library.version() });
        self.broadcast_snapshot();
    }

    /// Pin a profile (`None` = auto-detect).
    pub fn pin_profile(&self, profile_id: Option<String>) -> CoreResult<AppState> {
        let profile_id = profile_id.filter(|id| !id.trim().is_empty());
        if let Some(id) = profile_id.as_deref()
            && find(&self.profiles.read(), id).is_none()
        {
            return Err(CoreError::NotFound(format!("Profile '{id}' not found")));
        }
        self.mutate_settings(|s| s.ui.pinned_profile_id = profile_id);
        self.evaluate_profile(self.platform.foreground_process());
        self.emit_state();
        Ok(self.app_state())
    }

    /// Create or update a profile.
    pub fn save_profile(&self, profile: Profile) -> CoreResult<Profile> {
        let saved = self.library.save_profile(&profile)?;
        self.reload_profiles();
        if saved.id == self.active_profile_id() {
            self.refresh_hotkeys();
        }
        self.evaluate_profile(self.platform.foreground_process());
        self.emit_state();
        Ok(saved)
    }

    /// Delete a user profile (un-pins it when pinned).
    pub fn delete_profile(&self, profile_id: &str) -> CoreResult<()> {
        if let Some(p) = find(&self.profiles.read(), profile_id)
            && p.builtin
        {
            return Err(CoreError::Invalid("Built-in profiles cannot be deleted.".into()));
        }
        self.library.delete_profile(&profile_id.to_string())?;
        if self.settings.read().ui.pinned_profile_id.as_deref() == Some(profile_id) {
            self.mutate_settings(|s| s.ui.pinned_profile_id = None);
        }
        self.reload_profiles();
        self.evaluate_profile(self.platform.foreground_process());
        self.emit_state();
        Ok(())
    }

    /// Engine reported whether Mixed clips are sounding: hold or release the game's PTT key.
    /// Never presses in competitive profiles (PRD §11.3).
    pub fn on_clips_active(&self, active: bool) {
        if !active {
            self.release_auto_ptt();
            return;
        }
        let key = self.settings.read().hotkeys.auto_press_game_ptt.clone();
        let Some(key) = key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()) else { return };
        if self.active_profile().is_some_and(|p| p.competitive) {
            return;
        }
        let mut held = self.auto_ptt.lock();
        if held.is_some() {
            return;
        }
        match self.platform.send_key(&key, true) {
            Ok(()) => *held = Some(key),
            Err(e) => {
                drop(held);
                if !self.auto_ptt_warned.swap(true, Ordering::SeqCst) {
                    self.toast(ToastLevel::Warning, format!("Could not press the game's push-to-talk key ({key}): {e}"));
                }
            }
        }
    }

    /// Release the auto-pressed game PTT key, if held.
    pub fn release_auto_ptt(&self) {
        let key = self.auto_ptt.lock().take();
        if let Some(key) = key
            && let Err(e) = self.platform.send_key(&key, false)
        {
            tracing::warn!("could not release {key}: {e}");
        }
    }
}
