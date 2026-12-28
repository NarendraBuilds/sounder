//! Library change notifications: tell the UI, keep hotkeys/profiles current and send decks a
//! delta (or a snapshot when a delta can't describe the change).

use std::sync::atomic::Ordering;

use sounder_library::LibraryChange;

use super::AppCore;
use crate::deck_sync::build_delta;
use crate::events::{EV_LIBRARY_CHANGED, LibraryChanged, emit};

impl AppCore {
    /// React to a library change (called on the blocking pool for every change).
    pub(super) fn handle_library_change(&self, change: &LibraryChange) {
        emit(&*self.sink, EV_LIBRARY_CHANGED, &LibraryChanged { version: change.version });
        if change.profiles_changed {
            self.reload_profiles();
            self.evaluate_profile(self.platform.foreground_process());
        }
        if change.hotkeys_changed || change.profiles_changed {
            self.refresh_hotkeys();
        }
        if !change.deleted.is_empty() {
            let mut holds = self.holds.lock();
            for id in &change.deleted {
                holds.clips.remove(id);
            }
        }
        let base = self.deck.sent_version.swap(change.version, Ordering::SeqCst);
        if !self.deck_running() {
            return;
        }
        if change.presets_changed || base > change.version {
            self.broadcast_snapshot();
            if change.presets_changed {
                self.push_deck_state();
            }
            return;
        }
        if change.upserted.is_empty() && change.deleted.is_empty() && !change.pages_changed {
            return;
        }
        let vis = self.visibility();
        let pages = if change.pages_changed {
            let deck_settings = self.settings.read().deck.clone();
            match self.library.deck_pages(&vis, &deck_settings) {
                Ok(pages) => Some(pages),
                Err(e) => {
                    tracing::warn!("deck pages: {e}; sending a snapshot");
                    self.broadcast_snapshot();
                    return;
                }
            }
        } else {
            None
        };
        let library = &self.library;
        let delta = build_delta(
            base,
            change.version,
            &change.upserted,
            &change.deleted,
            |id| library.deck_clip(id, &vis).ok().flatten(),
            pages,
        );
        self.deck_broadcast(&delta);
    }
}
