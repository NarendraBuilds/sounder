//! Fuzzy text search over clip name, tags, source and transcript (nucleo-matcher).
//!
//! The query is split into words; **every** word must match at least one field. A word's score is
//! the best weighted score over the fields (name ×4, tags ×2, source ×1, transcript ×1) and the
//! clip's score is the sum over the words. Transcripts use substring matching (long free text
//! produces too many scattered fuzzy hits).

use std::collections::HashMap;
use std::sync::OnceLock;

use nucleo_matcher::pattern::{Atom, AtomKind, CaseMatching, Normalization};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use sounder_model::{Clip, Facet, taxonomy};

use crate::facets;

const NAME_WEIGHT: u32 = 4;
const TAG_WEIGHT: u32 = 2;
const SOURCE_WEIGHT: u32 = 1;
const TRANSCRIPT_WEIGHT: u32 = 1;
/// Longest transcript prefix that is searched.
const MAX_TRANSCRIPT_CHARS: usize = 20_000;
/// Longest query that is honored (in words).
const MAX_WORDS: usize = 16;

struct Word {
    fuzzy: Atom,
    substring: Atom,
    /// Minimum fuzzy score to accept.
    min_fuzzy: u16,
    /// Widest stretch of the haystack (in chars) a fuzzy match may cover; rejects matches whose
    /// letters are scattered across several words.
    max_span: u32,
}

/// A compiled text query. Not `Sync`; build one per query.
pub(crate) struct TextSearch {
    words: Vec<Word>,
    matcher: Matcher,
    buf: Vec<char>,
    indices: Vec<u32>,
}

type LabelMap = HashMap<Facet, HashMap<String, String>>;

fn labels() -> &'static LabelMap {
    static LABELS: OnceLock<LabelMap> = OnceLock::new();
    LABELS.get_or_init(|| {
        let mut map: LabelMap = HashMap::new();
        for def in taxonomy() {
            let entry = map.entry(def.facet).or_default();
            for v in def.values {
                entry.insert(v.id, v.label);
            }
        }
        map
    })
}

/// Display label of a facet value, if the taxonomy knows it.
pub(crate) fn value_label(facet: Facet, id: &str) -> Option<&'static str> {
    labels().get(&facet)?.get(id).map(String::as_str)
}

impl TextSearch {
    /// Compile `text`; `None` when it contains no searchable characters.
    pub(crate) fn new(text: &str) -> Option<Self> {
        let words: Vec<Word> = text
            .split_whitespace()
            .take(MAX_WORDS)
            .map(|w| {
                let chars = w.chars().count().min(u16::MAX as usize / 16) as u16;
                Word {
                    fuzzy: Atom::new(w, CaseMatching::Ignore, Normalization::Smart, AtomKind::Fuzzy, false),
                    substring: Atom::new(w, CaseMatching::Ignore, Normalization::Smart, AtomKind::Substring, false),
                    min_fuzzy: chars.saturating_mul(12),
                    max_span: u32::from(chars) * 2 + 2,
                }
            })
            .collect();
        if words.is_empty() {
            return None;
        }
        Some(Self { words, matcher: Matcher::new(Config::DEFAULT), buf: Vec::new(), indices: Vec::new() })
    }

    fn fuzzy(&mut self, word: usize, haystack: &str) -> Option<u32> {
        let w = &self.words[word];
        self.indices.clear();
        let score = w.fuzzy.indices(Utf32Str::new(haystack, &mut self.buf), &mut self.matcher, &mut self.indices)?;
        let first = self.indices.iter().min().copied().unwrap_or(0);
        let last = self.indices.iter().max().copied().unwrap_or(0);
        (score >= w.min_fuzzy && last - first < w.max_span).then_some(score as u32)
    }

    fn substring(&mut self, word: usize, haystack: &str) -> Option<u32> {
        let w = &self.words[word];
        w.substring.score(Utf32Str::new(haystack, &mut self.buf), &mut self.matcher).map(u32::from)
    }

    /// Relevance score of `clip`, or `None` when some query word matches no field.
    pub(crate) fn score(&mut self, clip: &Clip) -> Option<u32> {
        let mut tag_texts: Vec<&str> = Vec::new();
        for (facet, values) in &clip.tags {
            for v in values {
                tag_texts.push(v.as_str());
                if let Some(label) = value_label(*facet, v) {
                    tag_texts.push(label);
                }
            }
        }
        let source = facets::source_id(clip);
        let source_label = value_label(Facet::Source, source);
        let transcript: Option<String> = clip.transcript.as_deref().map(|t| {
            if t.len() > MAX_TRANSCRIPT_CHARS {
                t.chars().take(MAX_TRANSCRIPT_CHARS).collect()
            } else {
                t.to_owned()
            }
        });

        let mut total = 0u32;
        for word in 0..self.words.len() {
            let mut best: Option<u32> = None;
            let mut consider = |s: Option<u32>, weight: u32| {
                if let Some(s) = s {
                    let v = s * weight;
                    best = Some(best.map_or(v, |b| b.max(v)));
                }
            };
            consider(self.fuzzy(word, &clip.name), NAME_WEIGHT);
            for t in &tag_texts {
                consider(self.fuzzy(word, t), TAG_WEIGHT);
            }
            consider(self.fuzzy(word, source), SOURCE_WEIGHT);
            if let Some(label) = source_label {
                consider(self.fuzzy(word, label), SOURCE_WEIGHT);
            }
            if let Some(t) = transcript.as_deref() {
                consider(self.substring(word, t), TRANSCRIPT_WEIGHT);
            }
            total = total.saturating_add(best?);
        }
        Some(total)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use sounder_model::{ClipSettings, ContentRating, License, LoudnessProfile, Provenance};

    fn clip(name: &str) -> Clip {
        Clip {
            id: format!("c_{name}"),
            name: name.into(),
            file_name: "x.wav".into(),
            source_duration_ms: 1000,
            duration_ms: 1000,
            source_sample_rate: 48_000,
            source_channels: 1,
            lufs: None,
            peak_dbtp: None,
            norm_gain_db: 0.0,
            created_at: 0,
            play_count: 0,
            last_played_at: None,
            is_favorite: false,
            favorite_order: None,
            content_rating: ContentRating::Clean,
            loudness_profile: LoudnessProfile::Normal,
            misleading: false,
            transcript: None,
            tags: BTreeMap::new(),
            provenance: Some(Provenance {
                source_id: "myinstants".into(),
                source_url: None,
                license: License::Unknown,
                attribution: None,
                imported_at: 0,
            }),
            settings: ClipSettings::default(),
        }
    }

    #[test]
    fn blank_query_is_none() {
        assert!(TextSearch::new("   ").is_none());
    }

    #[test]
    fn fuzzy_name_match() {
        let mut s = TextSearch::new("vin bom").unwrap();
        assert!(s.score(&clip("Vine Boom")).is_some());
        assert!(s.score(&clip("Sad Trombone")).is_none());
    }

    #[test]
    fn all_words_must_match() {
        let mut s = TextSearch::new("vine airhorn").unwrap();
        assert!(s.score(&clip("Vine Boom")).is_none());
    }

    #[test]
    fn name_beats_tag() {
        let mut by_tag = clip("Something");
        by_tag.tags.insert(Facet::MemeType, vec!["reaction".into()]);
        let by_name = clip("Reaction Pack");
        let mut s = TextSearch::new("reaction").unwrap();
        let a = s.score(&by_name).unwrap();
        let b = s.score(&by_tag).unwrap();
        assert!(a > b, "{a} vs {b}");
    }

    #[test]
    fn tag_labels_and_source_and_transcript() {
        let mut c = clip("Clip");
        c.tags.insert(Facet::Agent, vec!["kay-o".into()]);
        c.transcript = Some("you have been warned, emotional damage".into());
        assert!(TextSearch::new("KAY/O").unwrap().score(&c).is_some());
        assert!(TextSearch::new("myinstants").unwrap().score(&c).is_some());
        assert!(TextSearch::new("damage").unwrap().score(&c).is_some());
        // Substring only for transcripts: scattered letters must not match.
        assert!(TextSearch::new("ydw").unwrap().score(&c).is_none());
    }

    #[test]
    fn scattered_matches_are_rejected() {
        let mut s = TextSearch::new("boom").unwrap();
        assert!(s.score(&clip("big bass of my room")).is_none());
        assert!(s.score(&clip("boom")).is_some());
        assert!(TextSearch::new("vine").unwrap().score(&clip("very insane noise effect")).is_none());
        // Typos and abbreviations within a short stretch still match.
        assert!(TextSearch::new("airhorn").unwrap().score(&clip("MLG Air Horn")).is_some());
        assert!(TextSearch::new("trmbone").unwrap().score(&clip("Sad Trombone")).is_some());
        assert!(TextSearch::new("brh").unwrap().score(&clip("Bruh")).is_some());
    }
}
