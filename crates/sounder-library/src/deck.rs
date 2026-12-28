//! Deck projections: clips and pages as the Android deck sees them.
//!
//! Page ids: `fav` (favorites), `col:<collection-id>`, `agent:<agent-id>`, `recent`.

use std::collections::{BTreeMap, HashMap};

use sounder_model::deck::{DeckClip, DeckPage, DeckPageKind};
use sounder_model::{Clip, DeckSettings, Facet, VALORANT_AGENTS, Visibility};

use crate::facets::{self, FacetContext};
use crate::query::Snapshot;
use crate::{Library, Result, hotkeys, search};

/// Page id of the favorites page.
pub(crate) const FAVORITES_PAGE_ID: &str = "fav";
/// Page id of the recently played page.
pub(crate) const RECENT_PAGE_ID: &str = "recent";
/// Number of clips on the recent page.
const RECENT_LEN: usize = 24;
/// Agent facet values that are not agents and get no page.
const NON_AGENT_IDS: &[&str] = &["announcer", "system"];

/// Page id of an on-deck collection.
pub(crate) fn collection_page_id(collection_id: &str) -> String {
    format!("col:{collection_id}")
}

/// Page id of an agent page.
pub(crate) fn agent_page_id(agent_id: &str) -> String {
    format!("agent:{agent_id}")
}

fn role_emoji(role: &str) -> &'static str {
    match role {
        "duelist" => "⚔️",
        "initiator" => "🔎",
        "controller" => "🌫️",
        "sentinel" => "🛡️",
        _ => "🎯",
    }
}

/// Project a clip for the deck.
pub(crate) fn deck_clip(clip: &Clip, ctx: &FacetContext, labels: &HashMap<String, String>) -> DeckClip {
    DeckClip {
        id: clip.id.clone(),
        name: clip.name.clone(),
        emoji: clip.settings.emoji.clone(),
        color: clip.settings.color.clone(),
        duration_ms: clip.duration_ms,
        is_favorite: clip.is_favorite,
        favorite_order: clip.favorite_order,
        playback_mode: clip.settings.playback_mode,
        hotkey: labels.get(&clip.id).cloned(),
        content_rating: clip.content_rating,
        misleading: clip.misleading,
        facets: facets::facet_map(clip, ctx),
    }
}

fn name_key(clip: &Clip) -> (String, &str) {
    (clip.name.to_lowercase(), clip.id.as_str())
}

/// Build the page list from a snapshot.
pub(crate) fn pages(snap: &Snapshot, vis: &Visibility, deck: &DeckSettings) -> Vec<DeckPage> {
    let visible: Vec<&Clip> = snap.clips.iter().filter(|c| facets::is_visible(c, vis)).collect();
    let mut pages = Vec::new();

    if deck.favorites_page {
        let mut favs: Vec<&Clip> = visible.iter().copied().filter(|c| c.is_favorite).collect();
        favs.sort_by(|a, b| {
            a.favorite_order.unwrap_or(i32::MAX).cmp(&b.favorite_order.unwrap_or(i32::MAX)).then_with(|| name_key(a).cmp(&name_key(b)))
        });
        pages.push(DeckPage {
            id: FAVORITES_PAGE_ID.into(),
            title: "Favorites".into(),
            emoji: "★".into(),
            kind: DeckPageKind::Favorites,
            clip_ids: favs.into_iter().map(|c| c.id.clone()).collect(),
        });
    }

    for col in snap.collections.iter().filter(|c| c.on_deck) {
        match snap.visible_members(&col.id, vis) {
            Ok(clip_ids) => pages.push(DeckPage {
                id: collection_page_id(&col.id),
                title: col.name.clone(),
                emoji: col.emoji.clone(),
                kind: DeckPageKind::Collection,
                clip_ids,
            }),
            Err(e) => tracing::warn!(collection = %col.id, error = %e, "skipping deck page"),
        }
    }

    if deck.agent_pages {
        let mut by_agent: BTreeMap<&str, Vec<&Clip>> = BTreeMap::new();
        for clip in &visible {
            for agent in clip.tags.get(&Facet::Agent).into_iter().flatten() {
                if !NON_AGENT_IDS.contains(&agent.as_str()) {
                    by_agent.entry(agent.as_str()).or_default().push(clip);
                }
            }
        }
        let known: Vec<(&str, &str, &str)> = VALORANT_AGENTS.to_vec();
        let mut order: Vec<&str> = known.iter().map(|(id, _, _)| *id).filter(|id| by_agent.contains_key(id)).collect();
        order.extend(by_agent.keys().copied().filter(|id| !known.iter().any(|(k, _, _)| k == id)));
        for agent in order {
            let Some(mut clips) = by_agent.remove(agent) else { continue };
            clips.sort_by_key(|a| name_key(a));
            clips.dedup_by(|a, b| a.id == b.id);
            let info = known.iter().find(|(id, _, _)| *id == agent);
            let title = info
                .map(|(_, name, _)| (*name).to_owned())
                .or_else(|| search::value_label(Facet::Agent, agent).map(str::to_owned))
                .unwrap_or_else(|| agent.to_owned());
            pages.push(DeckPage {
                id: agent_page_id(agent),
                title,
                emoji: role_emoji(info.map(|(_, _, role)| *role).unwrap_or("")).into(),
                kind: DeckPageKind::Agent,
                clip_ids: clips.into_iter().map(|c| c.id.clone()).collect(),
            });
        }
    }

    let mut recent: Vec<&Clip> = visible.iter().copied().filter(|c| c.last_played_at.is_some()).collect();
    recent.sort_by(|a, b| b.last_played_at.cmp(&a.last_played_at).then_with(|| name_key(a).cmp(&name_key(b))));
    recent.truncate(RECENT_LEN);
    pages.push(DeckPage {
        id: RECENT_PAGE_ID.into(),
        title: "Recent".into(),
        emoji: "🕘".into(),
        kind: DeckPageKind::Recent,
        clip_ids: recent.into_iter().map(|c| c.id.clone()).collect(),
    });
    pages
}

impl Library {
    /// Every visible clip as the deck sees it (hotkey label from the first enabled hotkey with a
    /// `playClip` step for the clip), ordered by name.
    pub fn deck_clips(&self, vis: &Visibility) -> Result<Vec<DeckClip>> {
        let snap = self.read(Snapshot::load)?;
        let labels = hotkeys::clip_labels(&snap.hotkeys);
        let mut visible: Vec<&Clip> = snap.clips.iter().filter(|c| facets::is_visible(c, vis)).collect();
        visible.sort_by_key(|a| name_key(a));
        Ok(visible.into_iter().map(|c| deck_clip(c, &snap.ctx, &labels)).collect())
    }

    /// One clip as the deck sees it; `None` when it does not exist or is hidden by `vis`.
    pub fn deck_clip(&self, id: &str, vis: &Visibility) -> Result<Option<DeckClip>> {
        let snap = self.read(Snapshot::load)?;
        let labels = hotkeys::clip_labels(&snap.hotkeys);
        Ok(snap.clip(id).filter(|c| facets::is_visible(c, vis)).map(|c| deck_clip(c, &snap.ctx, &labels)))
    }

    /// Deck pages: Favorites (if enabled), then `on_deck` collections, then one page per Valorant
    /// agent with clips (if enabled), then Recent (last 24 played).
    pub fn deck_pages(&self, vis: &Visibility, deck: &DeckSettings) -> Result<Vec<DeckPage>> {
        let snap = self.read(Snapshot::load)?;
        Ok(pages(&snap, vis, deck))
    }
}
