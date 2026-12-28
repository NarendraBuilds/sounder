//! Consistency checks of the bundled data files against the taxonomy and the source registry.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use sounder_content::ContentService;
use sounder_model::{Facet, FacetDef, IntegrationMode, SourceInfo, VALORANT_AGENTS, taxonomy};

fn facet_def(facet: Facet) -> FacetDef {
    taxonomy().into_iter().find(|d| d.facet == facet).expect("facet in taxonomy")
}

fn allowed_values(facet: Facet) -> BTreeSet<String> {
    facet_def(facet).values.into_iter().map(|v| v.id).collect()
}

/// Stored facets only, every value from the vocabulary (Custom is free-form), single-valued facets
/// with exactly one value.
fn check_tags(owner: &str, tags: &BTreeMap<Facet, Vec<String>>) {
    for (facet, values) in tags {
        assert!(!facet.is_derived(), "{owner}: derived facet {facet:?} in stored tags");
        assert!(!values.is_empty(), "{owner}: empty {facet:?}");
        let def = facet_def(*facet);
        if !def.multi {
            assert_eq!(values.len(), 1, "{owner}: {facet:?} is single-valued");
        }
        if *facet != Facet::Custom {
            let allowed = allowed_values(*facet);
            for v in values {
                assert!(allowed.contains(v), "{owner}: {facet:?} value {v:?} is not in the taxonomy");
            }
        }
        let unique: HashSet<_> = values.iter().collect();
        assert_eq!(unique.len(), values.len(), "{owner}: duplicate {facet:?} values");
    }
}

fn host(url: &str) -> String {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_ascii_lowercase)).unwrap_or_default()
}

#[test]
fn source_registry_is_consistent() {
    let sources = ContentService::bundled_sources();
    assert!(sources.len() >= 25, "{} sources", sources.len());
    let ids: HashSet<_> = sources.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids.len(), sources.len(), "duplicate source ids");
    for s in &sources {
        assert!(!s.name.trim().is_empty() && !s.description.trim().is_empty(), "{}: name/description", s.id);
        assert_eq!(s.verified_at, "2026-12-28", "{}: verifiedAt", s.id);
        assert!(s.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "{}: id format", s.id);
        if !s.url.is_empty() {
            assert!(s.url.starts_with("https://"), "{}: url {}", s.id, s.url);
        }
        if let Some(tos) = &s.tos_url {
            assert!(tos.starts_with("https://"), "{}: tosUrl {tos}", s.id);
        }
        check_tags(&s.id, &s.default_tags);
    }
    // Explicitly unsupported sources are off; every importable source is on by default.
    let game_files = sources.iter().find(|s| s.id == "valorant-game-files").expect("game files entry");
    assert_eq!(game_files.mode, IntegrationMode::Unsupported);
    assert!(!game_files.enabled);
    for s in sources.iter().filter(|s| s.mode != IntegrationMode::Unsupported) {
        assert!(s.enabled, "{} should be enabled by default", s.id);
    }
}

#[test]
fn every_prd_source_is_listed() {
    let sources = ContentService::bundled_sources();
    let by_id = |id: &str| -> SourceInfo { sources.iter().find(|s| s.id == id).cloned().unwrap_or_else(|| panic!("missing {id}")) };
    // PRD §7.1 / §7.2, plus the provenance-only entries.
    for id in [
        "myinstants",
        "101soundboards",
        "voicy",
        "blerp",
        "voicemod-tuna",
        "tiktok-creative-center",
        "tiktok",
        "youtube",
        "instagram",
        "reddit",
        "knowyourmeme",
        "freesound",
        "pixabay",
        "zapsplat",
        "bbc-sound-effects",
        "youtube-audio-library",
        "valorant-wiki",
        "valorant-api",
        "riot-developer-portal",
        "riot-legal",
        "sounds-resource",
        "youtube-valorant-voice-lines",
        "valorant-youtube",
        "valorant-game-files",
        "x",
        "url",
        "local",
        "starter-pack",
        "pack",
    ] {
        by_id(id);
    }
    assert_eq!(by_id("freesound").mode, IntegrationMode::Api);
    assert_eq!(by_id("tiktok-creative-center").mode, IntegrationMode::Reference);
    assert_eq!(by_id("knowyourmeme").mode, IntegrationMode::Reference);
    let valorant_api = by_id("valorant-api");
    assert!(valorant_api.notes.as_deref().unwrap_or("").contains("voiceLine"), "valorant-api notes mention voiceLine");
}

#[test]
fn source_facet_values_have_registry_entries() {
    let ids: HashSet<String> = ContentService::bundled_sources().into_iter().map(|s| s.id).collect();
    for v in allowed_values(Facet::Source) {
        assert!(ids.contains(&v), "Source facet value {v} has no registry entry");
    }
}

#[test]
fn trending_feed_is_consistent() {
    let trending = ContentService::bundled_trending();
    let sources = ContentService::bundled_sources();
    assert!(trending.len() >= 40, "{} trending items", trending.len());
    let ids: HashSet<_> = trending.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids.len(), trending.len(), "duplicate trending ids");

    let mut periods = BTreeSet::new();
    for t in &trending {
        let src = sources.iter().find(|s| s.id == t.source_id).unwrap_or_else(|| panic!("{}: unknown source {}", t.id, t.source_id));
        assert!(src.enabled, "{}: source {} is disabled", t.id, src.id);

        // Search links only: https, on the source's own host, with a non-empty query.
        let url = url::Url::parse(&t.url).unwrap_or_else(|e| panic!("{}: {e}", t.id));
        assert_eq!(url.scheme(), "https", "{}", t.id);
        assert_eq!(host(&t.url), host(&src.url), "{}: link host differs from the source's", t.id);
        let query: Vec<_> = url.query_pairs().filter(|(_, v)| !v.trim().is_empty()).collect();
        assert!(!query.is_empty(), "{}: not a search link", t.id);
        assert!(url.path().contains("search") || url.path().contains("results"), "{}: not a search link", t.id);

        assert!(!t.title.trim().is_empty(), "{}: title", t.id);
        assert!(t.description.as_deref().is_some_and(|d| !d.trim().is_empty()), "{}: description", t.id);
        assert!(t.emoji.as_deref().is_some_and(|e| !e.trim().is_empty()), "{}: emoji", t.id);
        let p = t.trend_period.as_str();
        let week_ok = p.len() == 8
            && p.starts_with("20")
            && p[..4].chars().all(|c| c.is_ascii_digit())
            && &p[4..6] == "-W"
            && p[6..].parse::<u8>().is_ok_and(|w| (1..=53).contains(&w));
        assert!(p == "classic" || week_ok, "{}: trendPeriod {p}", t.id);
        periods.insert(p.to_string());

        check_tags(&t.id, &t.tags);
        for facet in [Facet::Category, Facet::Era] {
            assert!(t.tags.get(&facet).is_some_and(|v| v.len() == 1), "{}: needs exactly one {facet:?}", t.id);
        }
    }
    assert!(periods.contains("2026-W53"), "this week's trends are present");
    assert!(periods.contains("classic"));
}

#[test]
fn trending_covers_every_meme_type_and_valorant() {
    let trending = ContentService::bundled_trending();
    let used: BTreeSet<String> = trending.iter().flat_map(|t| t.tags.get(&Facet::MemeType).cloned().unwrap_or_default()).collect();
    let all = allowed_values(Facet::MemeType);
    assert_eq!(all.len(), 17);
    let missing: Vec<_> = all.difference(&used).collect();
    assert!(missing.is_empty(), "meme types without a trending entry: {missing:?}");

    let valorant: Vec<_> = trending.iter().filter(|t| t.tags.get(&Facet::Category).is_some_and(|c| c == &["valorant"])).collect();
    assert!(valorant.len() >= 5, "{} Valorant entries", valorant.len());
    for t in &valorant {
        assert!(t.tags.contains_key(&Facet::Agent), "{}: agent tag", t.id);
        assert!(t.tags.contains_key(&Facet::LineType), "{}: lineType tag", t.id);
    }
    // Agent roles match the taxonomy's agent list.
    for t in &valorant {
        if let (Some(agents), Some(roles)) = (t.tags.get(&Facet::Agent), t.tags.get(&Facet::Role)) {
            for a in agents {
                let role = VALORANT_AGENTS.iter().find(|(id, _, _)| id == a).map(|(_, _, r)| *r);
                assert!(role.is_some_and(|r| roles.iter().any(|x| x == r)), "{}: role of {a}", t.id);
            }
        }
    }
}

#[test]
fn bundled_agents_match_the_model() {
    let agents = ContentService::bundled_agents();
    assert_eq!(agents.len(), VALORANT_AGENTS.len());
    for (id, name, role) in VALORANT_AGENTS {
        let a = agents.iter().find(|a| a.id == *id).unwrap_or_else(|| panic!("missing agent {id}"));
        assert_eq!(a.name, *name);
        assert_eq!(a.role, *role);
        assert!(a.icon_url.is_none(), "{id}: bundled list has no icons");
        assert!(!a.abilities.is_empty(), "{id}: abilities");
        assert!(a.abilities.iter().all(|ab| !ab.name.trim().is_empty() && !ab.slot.trim().is_empty()), "{id}: ability names");
    }
}
