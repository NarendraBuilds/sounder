//! Stored + derived facet values of a clip, visibility rules and tag normalization.

use std::collections::{BTreeMap, HashSet};

use sounder_model::{Clip, ContentRating, Facet, License, LoudnessProfile, Visibility, agent_id_from_name, length_bucket};

/// "Recently added" window (7 days).
pub(crate) const RECENTLY_ADDED_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// Maximum number of values kept per facet, and maximum length of one value.
const MAX_VALUES_PER_FACET: usize = 32;
const MAX_VALUE_CHARS: usize = 64;

/// Library-wide facts needed to derive the `status` facet.
#[derive(Debug, Clone, Default)]
pub(crate) struct FacetContext {
    pub now_ms: i64,
    /// Clips played by at least one enabled hotkey.
    pub hotkey_clips: HashSet<String>,
    /// Clips that appear in an on-deck collection.
    pub on_deck: HashSet<String>,
}

/// Facet values of one clip, indexed by `Facet as usize`.
pub(crate) struct FacetView<'a> {
    values: [Vec<&'a str>; Facet::ALL.len()],
}

impl<'a> FacetView<'a> {
    pub(crate) fn get(&self, facet: Facet) -> &[&'a str] {
        &self.values[facet as usize]
    }

    /// Whether the clip has at least one of `wanted` for `facet`.
    pub(crate) fn matches_any(&self, facet: Facet, wanted: &[String]) -> bool {
        let have = self.get(facet);
        wanted.iter().any(|w| have.contains(&w.as_str()))
    }
}

/// Value id of a loudness profile in the `loudness` facet.
pub(crate) fn loudness_id(p: LoudnessProfile) -> &'static str {
    match p {
        LoudnessProfile::Normal => "normal",
        LoudnessProfile::Loud => "loud",
        LoudnessProfile::EarRape => "ear-rape",
    }
}

/// Value id of a content rating in the `contentRating` facet.
pub(crate) fn rating_id(r: ContentRating) -> &'static str {
    match r {
        ContentRating::Clean => "clean",
        ContentRating::Mild => "mild",
        ContentRating::Explicit => "explicit",
    }
}

/// Value id of a license in the `license` facet.
pub(crate) fn license_id(l: License) -> &'static str {
    match l {
        License::Cc0 => "cc0",
        License::CcBy => "ccBy",
        License::CcByNc => "ccByNc",
        License::Pixabay => "pixabay",
        License::Generated => "generated",
        License::PersonalUse => "personalUse",
        License::Unknown => "unknown",
    }
}

/// Source id of a clip (`local` when it has no provenance).
pub(crate) fn source_id(clip: &Clip) -> &str {
    clip.provenance.as_ref().map(|p| p.source_id.as_str()).filter(|s| !s.is_empty()).unwrap_or("local")
}

/// Compute every facet value of `clip`.
pub(crate) fn facet_view<'a>(clip: &'a Clip, ctx: &FacetContext) -> FacetView<'a> {
    let mut values: [Vec<&'a str>; Facet::ALL.len()] = Default::default();
    for (facet, tags) in &clip.tags {
        if !facet.is_derived() {
            values[*facet as usize] = tags.iter().map(String::as_str).collect();
        }
    }
    values[Facet::Length as usize] = vec![length_bucket(clip.duration_ms)];
    values[Facet::Loudness as usize] = vec![loudness_id(clip.loudness_profile)];
    values[Facet::Source as usize] = vec![source_id(clip)];
    values[Facet::License as usize] =
        vec![license_id(clip.provenance.as_ref().map(|p| p.license).unwrap_or_default())];
    values[Facet::ContentRating as usize] = vec![rating_id(clip.content_rating)];
    let status = &mut values[Facet::Status as usize];
    if clip.is_favorite {
        status.push("favorite");
    }
    if ctx.hotkey_clips.contains(&clip.id) {
        status.push("has-hotkey");
    }
    if ctx.on_deck.contains(&clip.id) {
        status.push("on-deck");
    }
    if clip.created_at >= ctx.now_ms.saturating_sub(RECENTLY_ADDED_MS) {
        status.push("recently-added");
    }
    if clip.play_count == 0 {
        status.push("never-played");
    }
    if clip.misleading {
        status.push("misleading");
    }
    FacetView { values }
}

/// Owned stored + derived facets (empty facets omitted).
pub(crate) fn facet_map(clip: &Clip, ctx: &FacetContext) -> BTreeMap<Facet, Vec<String>> {
    let view = facet_view(clip, ctx);
    Facet::ALL
        .into_iter()
        .filter_map(|f| {
            let v = view.get(f);
            (!v.is_empty()).then(|| (f, v.iter().map(|s| (*s).to_owned()).collect()))
        })
        .collect()
}

/// Whether `clip` is visible under `vis` (explicit / ear-rape / misleading rules, PRD §11.3).
pub(crate) fn is_visible(clip: &Clip, vis: &Visibility) -> bool {
    if clip.content_rating == ContentRating::Explicit && !vis.show_explicit {
        return false;
    }
    if clip.loudness_profile == LoudnessProfile::EarRape && !vis.show_ear_rape {
        return false;
    }
    if clip.misleading && vis.hide_misleading {
        return false;
    }
    true
}

/// Visibility that shows everything (used for library-internal facts such as on-deck status).
pub(crate) fn show_all() -> Visibility {
    Visibility { show_explicit: true, show_ear_rape: true, hide_misleading: false }
}

/// Normalize one stored tag value: trimmed, bounded length; taxonomy facets are lower-kebab ids.
pub(crate) fn normalize_value(facet: Facet, value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let out = match facet {
        Facet::Custom => trimmed.split_whitespace().collect::<Vec<_>>().join(" "),
        Facet::Agent => agent_id_from_name(trimmed),
        _ => {
            let mut s = String::with_capacity(trimmed.len());
            for ch in trimmed.chars() {
                if ch.is_whitespace() || ch == '_' {
                    if !s.ends_with('-') && !s.is_empty() {
                        s.push('-');
                    }
                } else {
                    s.extend(ch.to_lowercase());
                }
            }
            s.trim_end_matches('-').to_owned()
        }
    };
    let out: String = out.chars().take(MAX_VALUE_CHARS).collect();
    (!out.is_empty()).then_some(out)
}

/// Normalize a stored-tag map: derived facets dropped, values normalized and de-duplicated,
/// empty facets removed.
pub(crate) fn normalize_tags(tags: &BTreeMap<Facet, Vec<String>>) -> BTreeMap<Facet, Vec<String>> {
    let mut out = BTreeMap::new();
    for (facet, values) in tags {
        if facet.is_derived() {
            continue;
        }
        let normalized = normalize_values(*facet, values);
        if !normalized.is_empty() {
            out.insert(*facet, normalized);
        }
    }
    out
}

/// Normalize the values of one facet.
pub(crate) fn normalize_values(facet: Facet, values: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for v in values {
        if let Some(n) = normalize_value(facet, v)
            && !out.contains(&n)
        {
            out.push(n);
            if out.len() >= MAX_VALUES_PER_FACET {
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sounder_model::{ClipSettings, Provenance};

    fn clip() -> Clip {
        Clip {
            id: "c_1".into(),
            name: "Test".into(),
            file_name: "c_1.wav".into(),
            source_duration_ms: 2000,
            duration_ms: 1500,
            source_sample_rate: 48_000,
            source_channels: 1,
            lufs: None,
            peak_dbtp: None,
            norm_gain_db: 0.0,
            created_at: 1_000,
            play_count: 0,
            last_played_at: None,
            is_favorite: true,
            favorite_order: Some(0),
            content_rating: ContentRating::Mild,
            loudness_profile: LoudnessProfile::EarRape,
            misleading: true,
            transcript: None,
            tags: BTreeMap::from([(Facet::Category, vec!["memes".to_string()])]),
            provenance: Some(Provenance {
                source_id: "myinstants".into(),
                source_url: None,
                license: License::CcBy,
                attribution: None,
                imported_at: 1_000,
            }),
            settings: ClipSettings::default(),
        }
    }

    #[test]
    fn derived_values() {
        let ctx = FacetContext {
            now_ms: 2_000,
            hotkey_clips: HashSet::from(["c_1".to_string()]),
            on_deck: HashSet::from(["c_1".to_string()]),
        };
        let map = facet_map(&clip(), &ctx);
        assert_eq!(map[&Facet::Category], vec!["memes"]);
        assert_eq!(map[&Facet::Length], vec!["short"]);
        assert_eq!(map[&Facet::Loudness], vec!["ear-rape"]);
        assert_eq!(map[&Facet::Source], vec!["myinstants"]);
        assert_eq!(map[&Facet::License], vec!["ccBy"]);
        assert_eq!(map[&Facet::ContentRating], vec!["mild"]);
        assert_eq!(
            map[&Facet::Status],
            vec!["favorite", "has-hotkey", "on-deck", "recently-added", "never-played", "misleading"]
        );
        assert!(!map.contains_key(&Facet::Mood));
    }

    #[test]
    fn license_ids_match_serde() {
        for l in [License::Cc0, License::CcBy, License::CcByNc, License::Pixabay, License::Generated, License::PersonalUse, License::Unknown] {
            assert_eq!(crate::db::enum_str(&l), license_id(l));
        }
    }

    #[test]
    fn visibility_rules() {
        let mut c = clip();
        c.loudness_profile = LoudnessProfile::Normal;
        c.misleading = false;
        assert!(is_visible(&c, &Visibility::default()));
        c.content_rating = ContentRating::Explicit;
        assert!(!is_visible(&c, &Visibility::default()));
        assert!(is_visible(&c, &Visibility { show_explicit: true, ..Default::default() }));
        c.content_rating = ContentRating::Clean;
        c.misleading = true;
        assert!(is_visible(&c, &Visibility::default()));
        assert!(!is_visible(&c, &Visibility { hide_misleading: true, ..Default::default() }));
        c.misleading = false;
        c.loudness_profile = LoudnessProfile::EarRape;
        assert!(!is_visible(&c, &Visibility::default()));
        assert!(is_visible(&c, &show_all()));
    }

    #[test]
    fn tag_normalization() {
        let tags = BTreeMap::from([
            (Facet::Category, vec![" Memes ".to_string(), "memes".to_string(), "".to_string()]),
            (Facet::Agent, vec!["KAY/O".to_string()]),
            (Facet::Custom, vec!["  My   Tag ".to_string()]),
            (Facet::Status, vec!["favorite".to_string()]),
            (Facet::Mood, vec!["  ".to_string()]),
            (Facet::MemeType, vec!["Fail Sad".to_string()]),
        ]);
        let n = normalize_tags(&tags);
        assert_eq!(n[&Facet::Category], vec!["memes"]);
        assert_eq!(n[&Facet::Agent], vec!["kay-o"]);
        assert_eq!(n[&Facet::Custom], vec!["My Tag"]);
        assert_eq!(n[&Facet::MemeType], vec!["fail-sad"]);
        assert!(!n.contains_key(&Facet::Status));
        assert!(!n.contains_key(&Facet::Mood));
    }
}
