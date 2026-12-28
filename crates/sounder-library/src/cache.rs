//! Byte-budgeted LRU cache of decoded/rendered clip audio.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// What a cache entry holds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum CacheKind {
    /// The decoded source, mono at 48 kHz, no settings applied.
    Source,
    /// The rendered playback buffer for a settings hash.
    Rendered(u64),
}

/// Cache key: clip id + kind.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct CacheKey {
    pub clip_id: String,
    pub kind: CacheKind,
}

impl CacheKey {
    pub(crate) fn source(clip_id: &str) -> Self {
        Self { clip_id: clip_id.to_owned(), kind: CacheKind::Source }
    }

    pub(crate) fn rendered(clip_id: &str, settings_hash: u64) -> Self {
        Self { clip_id: clip_id.to_owned(), kind: CacheKind::Rendered(settings_hash) }
    }
}

struct Entry {
    data: Arc<[f32]>,
    tick: u64,
}

/// LRU cache bounded by the total size of the stored sample buffers.
pub(crate) struct AudioCache {
    budget: usize,
    used: usize,
    tick: u64,
    entries: HashMap<CacheKey, Entry>,
    /// tick -> key, oldest first.
    order: BTreeMap<u64, CacheKey>,
}

/// Convert a MiB budget into bytes.
pub(crate) fn budget_bytes(mb: u32) -> usize {
    (mb as usize).saturating_mul(1024 * 1024)
}

fn size_of(data: &[f32]) -> usize {
    std::mem::size_of_val(data)
}

impl AudioCache {
    pub(crate) fn new(budget: usize) -> Self {
        Self { budget, used: 0, tick: 0, entries: HashMap::new(), order: BTreeMap::new() }
    }

    /// Change the budget, evicting least-recently-used entries if needed.
    pub(crate) fn set_budget(&mut self, budget: usize) {
        self.budget = budget;
        self.evict_to(self.budget);
    }

    fn next_tick(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    /// Look up an entry and mark it most recently used.
    pub(crate) fn get(&mut self, key: &CacheKey) -> Option<Arc<[f32]>> {
        let tick = self.next_tick();
        let entry = self.entries.get_mut(key)?;
        self.order.remove(&entry.tick);
        entry.tick = tick;
        self.order.insert(tick, key.clone());
        Some(entry.data.clone())
    }

    /// Insert (or replace) an entry. Buffers larger than the whole budget are not cached.
    pub(crate) fn insert(&mut self, key: CacheKey, data: Arc<[f32]>) {
        self.remove(&key);
        let size = size_of(&data);
        if size > self.budget {
            return;
        }
        self.evict_to(self.budget - size);
        let tick = self.next_tick();
        self.used += size;
        self.order.insert(tick, key.clone());
        self.entries.insert(key, Entry { data, tick });
    }

    fn remove(&mut self, key: &CacheKey) {
        if let Some(entry) = self.entries.remove(key) {
            self.order.remove(&entry.tick);
            self.used -= size_of(&entry.data);
        }
    }

    fn evict_to(&mut self, limit: usize) {
        while self.used > limit {
            let Some((_, key)) = self.order.pop_first() else { break };
            if let Some(entry) = self.entries.remove(&key) {
                self.used -= size_of(&entry.data);
            }
        }
    }

    /// Drop every entry of a clip.
    pub(crate) fn invalidate_clip(&mut self, clip_id: &str) {
        let keys: Vec<CacheKey> = self.entries.keys().filter(|k| k.clip_id == clip_id).cloned().collect();
        for key in keys {
            self.remove(&key);
        }
    }

    /// Drop only the rendered buffers of a clip (its decoded source stays valid).
    pub(crate) fn invalidate_rendered(&mut self, clip_id: &str) {
        let keys: Vec<CacheKey> = self
            .entries
            .keys()
            .filter(|k| k.clip_id == clip_id && matches!(k.kind, CacheKind::Rendered(_)))
            .cloned()
            .collect();
        for key in keys {
            self.remove(&key);
        }
    }

    #[cfg(test)]
    pub(crate) fn used_bytes(&self) -> usize {
        self.used
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buf(n: usize) -> Arc<[f32]> {
        vec![0.0f32; n].into()
    }

    #[test]
    fn evicts_least_recently_used() {
        let mut c = AudioCache::new(3 * 400);
        c.insert(CacheKey::source("a"), buf(100));
        c.insert(CacheKey::source("b"), buf(100));
        c.insert(CacheKey::source("c"), buf(100));
        assert_eq!(c.used_bytes(), 1200);
        assert!(c.get(&CacheKey::source("a")).is_some()); // a is now most recent
        c.insert(CacheKey::source("d"), buf(100));
        assert!(c.get(&CacheKey::source("b")).is_none(), "b was least recently used");
        assert!(c.get(&CacheKey::source("a")).is_some());
        assert!(c.get(&CacheKey::source("c")).is_some());
        assert!(c.get(&CacheKey::source("d")).is_some());
        assert_eq!(c.len(), 3);
        assert_eq!(c.used_bytes(), 1200);
    }

    #[test]
    fn oversized_entries_are_not_cached() {
        let mut c = AudioCache::new(100);
        c.insert(CacheKey::source("a"), buf(1000));
        assert_eq!(c.len(), 0);
        assert_eq!(c.used_bytes(), 0);
    }

    #[test]
    fn replace_and_invalidate() {
        let mut c = AudioCache::new(10_000);
        c.insert(CacheKey::source("a"), buf(10));
        c.insert(CacheKey::source("a"), buf(20));
        assert_eq!(c.used_bytes(), 80);
        c.insert(CacheKey::rendered("a", 1), buf(10));
        c.insert(CacheKey::rendered("b", 1), buf(10));
        c.invalidate_rendered("a");
        assert!(c.get(&CacheKey::source("a")).is_some());
        assert!(c.get(&CacheKey::rendered("a", 1)).is_none());
        c.invalidate_clip("a");
        assert!(c.get(&CacheKey::source("a")).is_none());
        assert_eq!(c.len(), 1);
        assert_eq!(c.used_bytes(), 40);
    }

    #[test]
    fn shrinking_budget_evicts() {
        let mut c = AudioCache::new(10_000);
        c.insert(CacheKey::source("a"), buf(100));
        c.insert(CacheKey::source("b"), buf(100));
        c.set_budget(400);
        assert_eq!(c.len(), 1);
        assert!(c.get(&CacheKey::source("b")).is_some());
    }
}
