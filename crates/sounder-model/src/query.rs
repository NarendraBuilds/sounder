use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ClipId, CollectionId, Facet};

/// Library query (PRD FR-4.4, FR-4.5).
///
/// Semantics: facets are **AND**ed with each other; values within one facet are **OR**ed.
/// `text` is a fuzzy match over name, tags, transcript and source.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct ClipQuery {
    pub text: Option<String>,
    pub facets: BTreeMap<Facet, Vec<String>>,
    /// Restrict to the members of a collection (manual or smart).
    pub collection_id: Option<CollectionId>,
    pub sort: SortOrder,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
    /// Visibility overrides; `None` = use the user's settings + active profile.
    pub visibility: Option<Visibility>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum SortOrder {
    /// Text relevance when `text` is set, else name.
    #[default]
    Relevance,
    Name,
    RecentlyAdded,
    RecentlyPlayed,
    MostPlayed,
    Duration,
    /// Favorites first in `favorite_order`, then by name.
    FavoriteOrder,
}

/// Which hidden-by-default content is visible (PRD §11.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct Visibility {
    pub show_explicit: bool,
    pub show_ear_rape: bool,
    /// Hide `misleading` clips (on for competitive game profiles).
    pub hide_misleading: bool,
}

impl Default for Visibility {
    fn default() -> Self {
        Self { show_explicit: false, show_ear_rape: false, hide_misleading: false }
    }
}

/// A user collection; becomes a page on the Android deck when `on_deck` is set (PRD FR-4.3, FR-4.6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct Collection {
    pub id: CollectionId,
    pub name: String,
    pub emoji: String,
    pub sort: i32,
    pub on_deck: bool,
    pub kind: CollectionKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "type")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum CollectionKind {
    /// Ordered list of clips.
    #[serde(rename_all = "camelCase")]
    Manual { clip_ids: Vec<ClipId> },
    /// Saved filter that updates automatically (e.g. "Trending + Short + Clean").
    #[serde(rename_all = "camelCase")]
    Smart { query: ClipQuery },
}

/// One page of query results plus per-facet value counts over the *whole* filtered result set
/// (ignoring `limit`/`offset`), used to render counts next to filter chips.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct ClipPage {
    pub clips: Vec<crate::Clip>,
    /// Number of clips matching the query before `limit`/`offset`.
    pub total: u32,
    /// facet -> value id -> count. Includes derived facets.
    pub facet_counts: BTreeMap<Facet, BTreeMap<String, u32>>,
}
