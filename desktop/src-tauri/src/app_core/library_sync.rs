//! Library change notifications: tell the UI, keep hotkeys/profiles current and send decks a
//! delta (or a snapshot when a delta can't describe the change).
//!
//! Plays bump no library version, so the core reports them itself: [`AppCore::note_play`] marks
//! a play and the coalesced [`AppCore::handle_plays`] tells the UI and refreshes the decks'
//! pages (Recent) without a snapshot.

use std::sync::atomic::Ordering;

use sounder_library::LibraryChange;
use sounder_model::deck::ServerMsg;
use sounder_model::{ClipId, Visibility};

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
        if !self.deck_running() {
            // The server stores the current version when it starts.
            return;
        }
        let base = self.deck.sent_version.load(Ordering::SeqCst);
        match self.deck_delta(base, change) {
            Some(delta) => {
                self.deck_broadcast(&delta);
                self.deck.sent_version.fetch_max(change.version, Ordering::SeqCst);
            }
            None => self.broadcast_snapshot(),
        }
        if change.presets_changed {
            self.push_deck_state();
        }
    }

    /// The delta that moves decks holding `base` past `change`, or `None` when only a snapshot
    /// can (presets changed, the decks are already ahead, the pages couldn't be built).
    ///
    /// Changes with nothing for the deck (hotkeys without a label change, profiles) still yield
    /// an empty delta: the library version moved, and the next delta's base must match the decks.
    pub(super) fn deck_delta(&self, base: u64, change: &LibraryChange) -> Option<ServerMsg> {
        if change.presets_changed || base > change.version {
            return None;
        }
        let vis = self.visibility();
        let pages = if change.pages_changed { Some(self.current_deck_pages(&vis)?) } else { None };
        let library = &self.library;
        Some(build_delta(
            base,
            change.version,
            &change.upserted,
            &change.deleted,
            |id| library.deck_clip(id, &vis).ok().flatten(),
            pages,
        ))
    }

    /// Deck pages under `vis` and the current deck settings (`None`, logged, on error).
    fn current_deck_pages(&self, vis: &Visibility) -> Option<Vec<sounder_model::deck::DeckPage>> {
        let deck_settings = self.settings.read().deck.clone();
        self.library
            .deck_pages(vis, &deck_settings)
            .inspect_err(|e| tracing::warn!("deck pages: {e}"))
            .ok()
    }

    /// A clip started playing (its play was recorded). `first` = it had never been played.
    /// Schedules a coalesced [`AppCore::handle_plays`].
    pub(super) fn note_play(&self, clip_id: &str, first: bool) {
        {
            let mut plays = self.plays.lock();
            plays.pending = true;
            if first && !plays.first.iter().any(|id| id == clip_id) {
                plays.first.push(clip_id.to_string());
            }
        }
        self.signals.plays.notify_one();
    }

    /// Report the plays since the last call: the UI refetches (recents, counts), decks get
    /// fresh pages and the clips whose `never-played` facet changed. No-op when nothing played.
    pub(super) fn handle_plays(&self) {
        let first = {
            let mut plays = self.plays.lock();
            if !std::mem::take(&mut plays.pending) {
                return;
            }
            std::mem::take(&mut plays.first)
        };
        emit(&*self.sink, EV_LIBRARY_CHANGED, &LibraryChanged { version: self.library.version() });
        if !self.deck_running() {
            return;
        }
        if let Some(delta) = self.plays_delta(&first) {
            self.deck_broadcast(&delta);
        }
    }

    /// The deck update for plays: a delta that keeps the decks' version (plays bump none) and
    /// carries the rebuilt pages plus the first-played clips.
    pub(super) fn plays_delta(&self, first: &[ClipId]) -> Option<ServerMsg> {
        let version = self.deck.sent_version.load(Ordering::SeqCst);
        let vis = self.visibility();
        let pages = self.current_deck_pages(&vis)?;
        let library = &self.library;
        Some(build_delta(version, version, first, &[], |id| library.deck_clip(id, &vis).ok().flatten(), Some(pages)))
    }
}
