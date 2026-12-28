//! Library queries: facet filters (AND across facets, OR within one), fuzzy text, visibility,
//! collection restriction, sorting, pagination and facet counts (PRD FR-4.4, FR-4.5).

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::Connection;
use sounder_model::{Clip, ClipPage, ClipQuery, Collection, CollectionKind, Facet, Hotkey, SortOrder, Visibility};

use crate::facets::{self, FacetContext};
use crate::search::TextSearch;
use crate::{Library, LibraryError, Result, collections, db, hotkeys, ids};

/// Deepest chain of smart collections referencing other collections that is evaluated.
pub(crate) const MAX_COLLECTION_DEPTH: usize = 8;

/// Facet value counts: facet -> value id -> count.
pub(crate) type FacetCounts = BTreeMap<Facet, BTreeMap<String, u32>>;

/// Everything a query needs, loaded in one go so evaluation runs without holding the DB lock.
pub(crate) struct Snapshot {
    pub clips: Vec<Clip>,
    pub collections: Vec<Collection>,
    pub hotkeys: Vec<Hotkey>,
    pub ctx: FacetContext,
    index: HashMap<String, usize>,
}

/// Result of evaluating a query: matching clip indices (sorted, before pagination) and counts.
pub(crate) struct Evaluation {
    pub matches: Vec<usize>,
    pub counts: FacetCounts,
}

impl Snapshot {
    /// Load clips, collections and hotkeys and derive the facet context.
    pub(crate) fn load(conn: &Connection) -> Result<Self> {
        let clips = db::load_clips(conn)?;
        let collections = collections::load_collections(conn)?;
        let hotkeys = hotkeys::load_hotkeys(conn)?;
        Ok(Self::build(clips, collections, hotkeys))
    }

    /// Assemble a snapshot from already loaded rows.
    pub(crate) fn build(clips: Vec<Clip>, collections: Vec<Collection>, hotkeys: Vec<Hotkey>) -> Self {
        let index = clips.iter().enumerate().map(|(i, c)| (c.id.clone(), i)).collect();
        let ctx = FacetContext {
            now_ms: ids::now_ms(),
            hotkey_clips: hotkeys::clips_with_hotkeys(&hotkeys),
            on_deck: HashSet::new(),
        };
        let mut snap = Self { clips, collections, hotkeys, ctx, index };
        snap.ctx.on_deck = snap.compute_on_deck();
        snap
    }

    /// Clips that appear in at least one on-deck collection (smart ones evaluated showing
    /// everything, before `on-deck` status is known).
    fn compute_on_deck(&self) -> HashSet<String> {
        let mut out = HashSet::new();
        let all = facets::show_all();
        for col in self.collections.iter().filter(|c| c.on_deck) {
            match self.members(&col.id, &all, 1) {
                Ok(members) => out.extend(members.into_iter().map(|i| self.clips[i].id.clone())),
                Err(e) => tracing::warn!(collection = %col.id, error = %e, "could not evaluate on-deck collection"),
            }
        }
        out
    }

    /// Index of a clip by id.
    pub(crate) fn position(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    /// A clip by id.
    pub(crate) fn clip(&self, id: &str) -> Option<&Clip> {
        self.position(id).map(|i| &self.clips[i])
    }

    /// A collection by id.
    pub(crate) fn collection(&self, id: &str) -> Option<&Collection> {
        self.collections.iter().find(|c| c.id == id)
    }

    /// Ordered member indices of a collection; manual collections ignore visibility here (the
    /// caller filters), smart ones are evaluated with `vis` (their saved visibility is ignored so
    /// a collection can never reveal content the caller hides).
    pub(crate) fn members(&self, id: &str, vis: &Visibility, depth: usize) -> Result<Vec<usize>> {
        if depth > MAX_COLLECTION_DEPTH {
            return Err(LibraryError::Invalid(format!(
                "smart collections are nested more than {MAX_COLLECTION_DEPTH} levels deep"
            )));
        }
        let Some(col) = self.collection(id) else {
            return Err(LibraryError::NotFound(format!("collection {id}")));
        };
        match &col.kind {
            CollectionKind::Manual { clip_ids } => Ok(clip_ids.iter().filter_map(|c| self.position(c)).collect()),
            CollectionKind::Smart { query } => {
                let inner = ClipQuery { visibility: None, ..query.clone() };
                let eval = self.evaluate(&inner, vis, depth + 1, false)?;
                Ok(paginate(&eval.matches, query.offset, query.limit).to_vec())
            }
        }
    }

    /// Visible member ids of a collection, in order.
    pub(crate) fn visible_members(&self, id: &str, vis: &Visibility) -> Result<Vec<String>> {
        Ok(self
            .members(id, vis, 0)?
            .into_iter()
            .filter(|&i| facets::is_visible(&self.clips[i], vis))
            .map(|i| self.clips[i].id.clone())
            .collect())
    }

    /// Filter + sort (no pagination). `depth` > 0 means a nested smart-collection evaluation,
    /// where a missing referenced collection yields no clips instead of an error.
    pub(crate) fn evaluate(&self, query: &ClipQuery, vis: &Visibility, depth: usize, want_counts: bool) -> Result<Evaluation> {
        // Collection restriction (keeps the collection order for the default sort).
        let mut collection_rank: Option<HashMap<usize, usize>> = None;
        let candidates: Vec<usize> = match query.collection_id.as_deref().filter(|c| !c.is_empty()) {
            Some(cid) => match self.members(cid, vis, depth) {
                Ok(members) => {
                    let mut rank = HashMap::with_capacity(members.len());
                    let mut ordered = Vec::with_capacity(members.len());
                    for i in members {
                        if let std::collections::hash_map::Entry::Vacant(slot) = rank.entry(i) {
                            slot.insert(ordered.len());
                            ordered.push(i);
                        }
                    }
                    collection_rank = Some(rank);
                    ordered
                }
                Err(LibraryError::NotFound(_)) if depth > 0 => Vec::new(),
                Err(e) => return Err(e),
            },
            None => (0..self.clips.len()).collect(),
        };

        let filters: Vec<(Facet, &[String])> = query
            .facets
            .iter()
            .filter(|(_, values)| !values.is_empty())
            .map(|(f, v)| (*f, v.as_slice()))
            .collect();
        let mut search = query.text.as_deref().and_then(TextSearch::new);
        let mut counts = FacetCounts::new();
        let mut matches: Vec<usize> = Vec::new();
        let mut scores: HashMap<usize, u32> = HashMap::new();

        for i in candidates {
            let clip = &self.clips[i];
            if !facets::is_visible(clip, vis) {
                continue;
            }
            if let Some(search) = search.as_mut() {
                match search.score(clip) {
                    Some(score) => {
                        scores.insert(i, score);
                    }
                    None => continue,
                }
            }
            let view = facets::facet_view(clip, &self.ctx);
            let mut failing: Option<Facet> = None;
            let mut failures = 0usize;
            for (facet, wanted) in &filters {
                if !view.matches_any(*facet, wanted) {
                    failures += 1;
                    failing = Some(*facet);
                    if failures > 1 {
                        break;
                    }
                }
            }
            if want_counts {
                match (failures, failing) {
                    (0, _) => {
                        for facet in Facet::ALL {
                            count(&mut counts, facet, view.get(facet));
                        }
                    }
                    // Counts for a facet ignore that facet's own filter, so chips show how many
                    // clips selecting another value would add.
                    (1, Some(facet)) => count(&mut counts, facet, view.get(facet)),
                    _ => {}
                }
            }
            if failures == 0 {
                matches.push(i);
            }
        }

        self.sort(&mut matches, query, &scores, collection_rank.as_ref());
        Ok(Evaluation { matches, counts })
    }

    fn sort(&self, matches: &mut [usize], query: &ClipQuery, scores: &HashMap<usize, u32>, rank: Option<&HashMap<usize, usize>>) {
        let names: HashMap<usize, String> = matches.iter().map(|&i| (i, self.clips[i].name.to_lowercase())).collect();
        let by_name = |a: &usize, b: &usize| {
            names[a].cmp(&names[b]).then_with(|| self.clips[*a].id.cmp(&self.clips[*b].id))
        };
        let clip = |i: &usize| &self.clips[*i];
        let has_text = query.text.as_deref().is_some_and(|t| !t.trim().is_empty());
        match query.sort {
            SortOrder::Relevance if has_text => matches.sort_by(|a, b| {
                scores.get(b).copied().unwrap_or(0).cmp(&scores.get(a).copied().unwrap_or(0)).then_with(|| by_name(a, b))
            }),
            SortOrder::Relevance => match rank {
                Some(rank) => matches.sort_by_key(|i| rank.get(i).copied().unwrap_or(usize::MAX)),
                None => matches.sort_by(by_name),
            },
            SortOrder::Name => matches.sort_by(by_name),
            SortOrder::RecentlyAdded => {
                matches.sort_by(|a, b| clip(b).created_at.cmp(&clip(a).created_at).then_with(|| by_name(a, b)))
            }
            SortOrder::RecentlyPlayed => matches.sort_by(|a, b| {
                cmp_desc_none_last(clip(a).last_played_at, clip(b).last_played_at).then_with(|| by_name(a, b))
            }),
            SortOrder::MostPlayed => matches.sort_by(|a, b| {
                clip(b)
                    .play_count
                    .cmp(&clip(a).play_count)
                    .then_with(|| cmp_desc_none_last(clip(a).last_played_at, clip(b).last_played_at))
                    .then_with(|| by_name(a, b))
            }),
            SortOrder::Duration => {
                matches.sort_by(|a, b| clip(a).duration_ms.cmp(&clip(b).duration_ms).then_with(|| by_name(a, b)))
            }
            SortOrder::FavoriteOrder => matches.sort_by(|a, b| {
                let key = |i: &usize| {
                    let c = clip(i);
                    (!c.is_favorite, if c.is_favorite { c.favorite_order.unwrap_or(i32::MAX) } else { 0 })
                };
                key(a).cmp(&key(b)).then_with(|| by_name(a, b))
            }),
        }
    }
}

fn count(counts: &mut FacetCounts, facet: Facet, values: &[&str]) {
    if values.is_empty() {
        return;
    }
    let entry = counts.entry(facet).or_default();
    for v in values {
        *entry.entry((*v).to_owned()).or_insert(0) += 1;
    }
}

/// Descending order with `None` last.
fn cmp_desc_none_last(a: Option<i64>, b: Option<i64>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => b.cmp(&a),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Apply `offset`/`limit` to an ordered list.
pub(crate) fn paginate<T>(items: &[T], offset: Option<u32>, limit: Option<u32>) -> &[T] {
    let start = (offset.unwrap_or(0) as usize).min(items.len());
    let end = match limit {
        Some(l) => start.saturating_add(l as usize).min(items.len()),
        None => items.len(),
    };
    &items[start..end]
}

/// Facet context for a single clip lookup. Avoids loading every clip unless an on-deck smart
/// collection needs evaluating.
pub(crate) fn load_context(conn: &Connection) -> Result<FacetContext> {
    let cols = collections::load_collections(conn)?;
    if cols.iter().any(|c| c.on_deck && matches!(c.kind, CollectionKind::Smart { .. })) {
        return Ok(Snapshot::load(conn)?.ctx);
    }
    let hotkeys = hotkeys::load_hotkeys(conn)?;
    let mut on_deck = HashSet::new();
    for col in cols.into_iter().filter(|c| c.on_deck) {
        if let CollectionKind::Manual { clip_ids } = col.kind {
            on_deck.extend(clip_ids);
        }
    }
    Ok(FacetContext { now_ms: ids::now_ms(), hotkey_clips: hotkeys::clips_with_hotkeys(&hotkeys), on_deck })
}

impl Library {
    /// Filtered, sorted, paginated query (facets AND, values within a facet OR, fuzzy text over
    /// name/tags/transcript/source via nucleo) plus facet counts. `vis` is applied unless
    /// `query.visibility` overrides it.
    ///
    /// Facet counts cover the whole filtered result (ignoring `limit`/`offset`); the counts of a
    /// facet ignore that facet's own filter so the UI can show what each chip would add.
    /// Unknown `collection_id` fails with [`LibraryError::NotFound`].
    pub fn query(&self, query: &ClipQuery, vis: &Visibility) -> Result<ClipPage> {
        let snap = self.read(Snapshot::load)?;
        let vis = query.visibility.unwrap_or(*vis);
        let eval = snap.evaluate(query, &vis, 0, true)?;
        let total = eval.matches.len().min(u32::MAX as usize) as u32;
        let clips = paginate(&eval.matches, query.offset, query.limit).iter().map(|&i| snap.clips[i].clone()).collect();
        Ok(ClipPage { clips, total, facet_counts: eval.counts })
    }

    /// Stored + derived facet values for a clip (derived: length, loudness, source, license,
    /// contentRating, status).
    pub fn clip_facets(&self, clip: &Clip) -> BTreeMap<Facet, Vec<String>> {
        let ctx = self.read(load_context).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "could not load facet context");
            FacetContext { now_ms: ids::now_ms(), ..Default::default() }
        });
        facets::facet_map(clip, &ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pagination_bounds() {
        let items = [1, 2, 3, 4, 5];
        assert_eq!(paginate(&items, None, None), &items);
        assert_eq!(paginate(&items, Some(1), Some(2)), &[2, 3]);
        assert_eq!(paginate(&items, Some(4), Some(10)), &[5]);
        assert!(paginate(&items, Some(10), None).is_empty());
        assert!(paginate(&items, None, Some(0)).is_empty());
        assert_eq!(paginate(&items, Some(0), Some(u32::MAX)), &items);
    }

    #[test]
    fn none_sorts_last() {
        let mut v = vec![None, Some(1), Some(3), None, Some(2)];
        v.sort_by(|a, b| cmp_desc_none_last(*a, *b));
        assert_eq!(v, vec![Some(3), Some(2), Some(1), None, None]);
    }
}
