//! Keyword heuristics for automatic tagging at import (PRD §8.3).
//!
//! The clip name (and, when known, source) is tokenized and matched against small keyword lists.
//! Every produced value is an exact taxonomy value id (see `sounder_model::taxonomy`).

use std::collections::BTreeMap;

use sounder_model::{ContentRating, Facet, LoudnessProfile, VALORANT_AGENTS};

/// Result of the heuristics.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct AutoTags {
    /// Stored-facet tags to merge into the clip's tags.
    pub tags: BTreeMap<Facet, Vec<String>>,
    pub content_rating: ContentRating,
    /// Loudness suggested by the name (`earrape` -> ear-rape, `bass boosted` -> loud).
    pub loudness: Option<LoudnessProfile>,
}

/// Tokenized text: lowercase alphanumeric words. CamelCase and letter/digit boundaries split words.
#[derive(Debug, Clone)]
pub(crate) struct Tokens {
    words: Vec<String>,
    compact: String,
}

impl Tokens {
    pub(crate) fn new(text: &str) -> Self {
        let mut spaced = String::with_capacity(text.len() + 8);
        let mut prev: Option<char> = None;
        for ch in text.chars() {
            if ch == '\'' || ch == '’' {
                continue; // "let's" -> "lets"
            }
            if let Some(p) = prev {
                let camel = p.is_lowercase() && ch.is_uppercase();
                let digit_edge = (p.is_alphabetic() && ch.is_ascii_digit()) || (p.is_ascii_digit() && ch.is_alphabetic());
                if camel || digit_edge {
                    spaced.push(' ');
                }
            }
            if ch.is_alphanumeric() {
                spaced.extend(ch.to_lowercase());
            } else {
                spaced.push(' ');
            }
            prev = Some(ch);
        }
        let words: Vec<String> = spaced.split_whitespace().map(str::to_owned).collect();
        let compact = words.concat();
        Self { words, compact }
    }

    /// Whether `phrase` (space-separated words) appears as consecutive words.
    pub(crate) fn has(&self, phrase: &str) -> bool {
        let parts: Vec<&str> = phrase.split(' ').filter(|p| !p.is_empty()).collect();
        if parts.is_empty() || parts.len() > self.words.len() {
            return false;
        }
        self.words.windows(parts.len()).any(|w| w.iter().zip(&parts).all(|(a, b)| a == b))
    }

    fn has_any(&self, phrases: &[&str]) -> bool {
        phrases.iter().any(|p| self.has(p))
    }

    fn compact_contains(&self, needle: &str) -> bool {
        self.compact.contains(needle)
    }
}

/// (memeType value id, keywords, implied mood)
const MEME_RULES: &[(&str, &[&str], Option<&str>)] = &[
    ("reaction", &["boom", "vine boom", "bruh", "pipe", "metal pipe", "bonk", "thud", "slap", "punch", "impact", "dun dun", "oh no"], Some("funny")),
    ("fail-sad", &["sad", "violin", "sad violin", "fail", "trombone", "sad trombone", "womp", "moye", "moye moye", "cry", "crying", "wah wah"], Some("sad")),
    ("hype-victory", &["airhorn", "air horn", "sheesh", "lets go", "letsgo", "lets goo", "lets gooo", "victory", "hype", "mlg", "yeah boi", "yeah boy", "winner"], Some("hype")),
    ("taunt-roast", &["emotional damage", "skill issue", "roast", "taunt", "rekt", "noob", "bozo", "ez", "get good"], Some("sarcastic")),
    ("suspense", &["suspense", "tension", "inception", "bwaaa", "bwaa", "think music", "jeopardy", "drumroll", "drum roll", "dramatic"], None),
    ("confusion-absurd", &["huh", "bing chilling", "confused", "confusion", "wait what", "absurd"], Some("funny")),
    ("wholesome", &["yay", "aww", "awww", "uwu", "cute", "wholesome"], Some("wholesome")),
    ("scare", &["scare", "jumpscare", "jump scare", "scream", "screaming", "boo", "horror"], Some("scary")),
    ("bass-boosted", &["bass boosted", "bassboosted", "bass boost", "distorted", "earrape", "ear rape"], None),
    ("music-sting", &["phonk", "rizz music", "music sting", "sting", "beat drop", "edit audio"], None),
    ("movie-tv", &["movie", "film", "tv", "sitcom", "movie quote"], None),
    ("anime", &["nani", "ara ara", "ara", "anime", "omae wa", "kawaii", "senpai", "yamete", "dattebayo"], None),
    ("gaming", &["minecraft", "mario", "wasted", "oof", "roblox", "gta", "mission passed", "game over", "level up", "fortnite", "among us", "sus"], None),
    ("regional-desi", &["desi", "bhai", "bollywood", "ye kya", "arey", "arre"], None),
    ("regional-other", &["brasil", "latam", "pinoy", "turkish meme", "arabic meme"], None),
    ("tts-brainrot", &["tts", "skibidi", "rizz", "gyatt", "sigma", "ohio", "fanum", "mewing", "brainrot"], Some("funny")),
    ("vine-classic", &["vine"], Some("funny")),
];

/// (mood value id, keywords)
const MOOD_RULES: &[(&str, &[&str])] = &[
    ("rage", &["rage", "angry", "furious", "mad"]),
    ("cringe", &["cringe"]),
    ("toxic-lite", &["toxic"]),
    ("funny", &["funny", "lol", "lmao", "haha"]),
    ("hype", &["hype"]),
    ("sad", &["sad"]),
    ("scary", &["scary", "creepy"]),
];

/// Keywords that make a clip "sfx" when nothing more specific matched.
const SFX_WORDS: &[&str] = &[
    "sfx", "whoosh", "swoosh", "laser", "beep", "click", "explosion", "explode", "ding", "buzzer", "alarm", "coin",
    "rimshot", "footstep", "footsteps", "door", "knock", "gunshot", "bell", "pop", "zap", "glass", "siren",
    "notification", "chime", "applause", "clap", "crowd", "cheer", "snare", "riser", "sound effect",
];

/// Words that indicate a Valorant clip on their own.
const VALORANT_WORDS: &[&str] = &["valorant", "valo", "vct", "voiceline", "voice line"];

/// Agent names that are also common words; they only count with other Valorant context.
const AMBIGUOUS_AGENTS: &[&str] = &[
    "fade", "neon", "iso", "omen", "sage", "viper", "breach", "harbor", "chamber", "hush", "veto", "phoenix",
    "deadlock", "clove",
];

/// (lineType value id, keywords). Applied only in a Valorant context.
const LINE_RULES: &[(&str, &[&str])] = &[
    ("ultimate-enemy", &["enemy ult", "enemy ultimate", "ult enemy", "ultimate enemy"]),
    ("ultimate", &["ult", "ultimate", "ulti", "ulting"]),
    ("ability-callout", &["ability", "flash", "smoke", "wall", "callout", "utility", "util"]),
    ("kill", &["kill", "kills", "first blood", "double kill", "triple kill", "quadra kill", "multikill", "multi kill", "triple", "quadra"]),
    ("ace-clutch", &["ace", "clutch"]),
    ("spike", &["spike", "plant", "planted", "planting", "defuse", "defused", "defusing"]),
    ("round-start", &["round start", "buy phase", "greeting", "greetings"]),
    ("agent-interaction", &["interaction", "banter", "taunt"]),
    ("match-end", &["victory", "defeat", "match end", "match start", "match won", "match lost", "gg"]),
    ("select-lock-in", &["lock in", "locked in", "lockin", "agent select", "select", "selected", "pick"]),
    ("announcer-system", &["announcer", "last round", "match point", "switching sides", "overtime", "round won", "round lost"]),
    ("sfx", &["sfx", "beep", "footstep", "footsteps", "operator", "gunshot", "sound effect"]),
];

/// Line keywords strong enough to establish a Valorant context together with an ambiguous agent name.
const STRONG_LINE_WORDS: &[&str] = &["ult", "ultimate", "spike", "lock in", "locked in", "agent select", "voice line", "voiceline", "ace", "clutch"];

/// (language value id, keywords)
const LANGUAGE_RULES: &[(&str, &[&str])] = &[
    ("en", &["english"]),
    ("hi", &["hindi", "bollywood"]),
    ("ta", &["tamil"]),
    ("te", &["telugu"]),
    ("es", &["spanish", "espanol"]),
    ("pt-br", &["portuguese", "brazil", "brasil", "ptbr", "pt br"]),
    ("ja", &["japanese", "jp", "nihongo"]),
    ("ko", &["korean"]),
    ("ar", &["arabic"]),
    ("tr", &["turkish", "turkce"]),
    ("ru", &["russian"]),
    ("fil", &["filipino", "tagalog", "pinoy"]),
];

const EXPLICIT_WORDS: &[&str] = &[
    "shit", "shitty", "bullshit", "bitch", "bitches", "cunt", "dick", "cock", "pussy", "nsfw", "porn", "sex",
    "horny", "moan", "moaning", "asshole", "nude", "nudes", "cum", "whore", "slut",
];

const MILD_WORDS: &[&str] = &[
    "damn", "dammit", "hell", "crap", "ass", "bastard", "wtf", "omfg", "piss", "pissed", "bloody", "sucks", "stfu",
    "sexy", "screw",
];

/// Content rating suggested by the words in `tokens`.
pub(crate) fn content_rating(tokens: &Tokens) -> ContentRating {
    if tokens.compact_contains("fuck") || EXPLICIT_WORDS.iter().any(|w| tokens.has(w)) {
        ContentRating::Explicit
    } else if MILD_WORDS.iter().any(|w| tokens.has(w)) {
        ContentRating::Mild
    } else {
        ContentRating::Clean
    }
}

/// Loudness profile suggested by the name.
pub(crate) fn loudness_hint(tokens: &Tokens) -> Option<LoudnessProfile> {
    if tokens.compact_contains("earrape") {
        Some(LoudnessProfile::EarRape)
    } else if tokens.compact_contains("bassboost") || tokens.has("loud") {
        Some(LoudnessProfile::Loud)
    } else {
        None
    }
}

fn push(tags: &mut BTreeMap<Facet, Vec<String>>, facet: Facet, value: &str) {
    let values = tags.entry(facet).or_default();
    if !values.iter().any(|v| v == value) {
        values.push(value.to_owned());
    }
}

/// Run the heuristics over `text` (usually the clip name). `source_id` and `existing` (the
/// user-provided tags) give extra context, e.g. an explicit `valorant` category.
pub(crate) fn auto_tag(text: &str, source_id: &str, existing: &BTreeMap<Facet, Vec<String>>) -> AutoTags {
    let tokens = Tokens::new(text);
    let mut tags: BTreeMap<Facet, Vec<String>> = BTreeMap::new();
    let existing_has = |facet: Facet, value: &str| existing.get(&facet).is_some_and(|v| v.iter().any(|x| x == value));

    // ---- Valorant ----
    let valorant_mentioned = tokens.has_any(VALORANT_WORDS)
        || source_id == "valorant-wiki"
        || existing_has(Facet::Category, "valorant")
        || existing.get(&Facet::Agent).is_some_and(|v| !v.is_empty());
    let strong_line = tokens.has_any(STRONG_LINE_WORDS);
    let mut agent_found = false;
    for (id, name, role) in VALORANT_AGENTS {
        let spaced_id = id.replace('-', " ");
        let name_tokens = Tokens::new(name);
        let name_phrase = name_tokens.words.join(" ");
        let compact_id = id.replace('-', "");
        let matched = tokens.has(&spaced_id) || tokens.has(&name_phrase) || tokens.has(&compact_id);
        if !matched {
            continue;
        }
        if AMBIGUOUS_AGENTS.contains(id) && !(valorant_mentioned || strong_line) {
            continue;
        }
        agent_found = true;
        push(&mut tags, Facet::Agent, id);
        push(&mut tags, Facet::Role, role);
    }
    let valorant = valorant_mentioned || agent_found;
    if valorant {
        if tokens.has("announcer") {
            push(&mut tags, Facet::Agent, "announcer");
        }
        let mut enemy_ult = false;
        for (line, words) in LINE_RULES {
            if *line == "ultimate" && enemy_ult {
                continue;
            }
            if tokens.has_any(words) {
                if *line == "ultimate-enemy" {
                    enemy_ult = true;
                }
                push(&mut tags, Facet::LineType, line);
            }
        }
    }

    // ---- memes (skipped for Valorant voice lines unless explicitly categorized as memes) ----
    let memes_allowed = !valorant || existing_has(Facet::Category, "memes");
    let mut meme_found = false;
    if memes_allowed {
        for (meme, words, mood) in MEME_RULES {
            if tokens.has_any(words) {
                meme_found = true;
                push(&mut tags, Facet::MemeType, meme);
                if let Some(mood) = mood {
                    push(&mut tags, Facet::Mood, mood);
                }
            }
        }
        if tokens.has("vine") {
            push(&mut tags, Facet::Era, "vine-era");
        }
    }
    for (mood, words) in MOOD_RULES {
        if tokens.has_any(words) {
            push(&mut tags, Facet::Mood, mood);
        }
    }

    // ---- language ----
    let mut foreign_language = false;
    for (lang, words) in LANGUAGE_RULES {
        if tokens.has_any(words) {
            push(&mut tags, Facet::Language, lang);
            if *lang != "en" {
                foreign_language = true;
            }
        }
    }
    if valorant && foreign_language {
        push(&mut tags, Facet::LineType, "localized");
    }

    // ---- category ----
    if valorant {
        push(&mut tags, Facet::Category, "valorant");
    } else if meme_found {
        push(&mut tags, Facet::Category, "memes");
    } else if tokens.has_any(SFX_WORDS) {
        push(&mut tags, Facet::Category, "sfx");
    }

    AutoTags { tags, content_rating: content_rating(&tokens), loudness: loudness_hint(&tokens) }
}

/// Facets that hold a single value; auto-tags never add a second value to them.
pub(crate) fn is_single_valued(facet: Facet) -> bool {
    matches!(facet, Facet::Category | Facet::Era)
}

/// Merge `auto` into `tags` (existing values win for single-valued facets).
pub(crate) fn merge(tags: &mut BTreeMap<Facet, Vec<String>>, auto: BTreeMap<Facet, Vec<String>>) {
    for (facet, values) in auto {
        let entry = tags.entry(facet).or_default();
        if is_single_valued(facet) && !entry.is_empty() {
            continue;
        }
        for value in values {
            if is_single_valued(facet) && !entry.is_empty() {
                break;
            }
            if !entry.contains(&value) {
                entry.push(value);
            }
        }
    }
    tags.retain(|_, v| !v.is_empty());
}

#[cfg(test)]
mod tests {
    use super::*;
    use sounder_model::taxonomy;

    fn tag(text: &str) -> AutoTags {
        auto_tag(text, "local", &BTreeMap::new())
    }

    fn values(t: &AutoTags, f: Facet) -> Vec<&str> {
        t.tags.get(&f).map(|v| v.iter().map(String::as_str).collect()).unwrap_or_default()
    }

    #[test]
    fn tokenizer_splits_camel_case_and_digits() {
        let t = Tokens::new("VineBoom_final2.mp3 Let's GO");
        assert!(t.has("vine boom"));
        assert!(t.has("final"));
        assert!(t.has("2"));
        assert!(t.has("lets go"));
        assert!(!t.has("boom vine"));
    }

    #[test]
    fn meme_keywords() {
        let t = tag("vine boom");
        assert_eq!(values(&t, Facet::MemeType), vec!["reaction", "vine-classic"]);
        assert_eq!(values(&t, Facet::Category), vec!["memes"]);
        assert_eq!(values(&t, Facet::Era), vec!["vine-era"]);
        assert!(values(&t, Facet::Mood).contains(&"funny"));

        assert_eq!(values(&tag("sad_violin"), Facet::MemeType), vec!["fail-sad"]);
        assert_eq!(values(&tag("MLG Airhorn"), Facet::MemeType), vec!["hype-victory"]);
        assert_eq!(values(&tag("lets go"), Facet::MemeType), vec!["hype-victory"]);
        assert_eq!(values(&tag("suspense"), Facet::MemeType), vec!["suspense"]);
        assert_eq!(values(&tag("ara ara"), Facet::MemeType), vec!["anime"]);
        assert_eq!(values(&tag("skibidi tts"), Facet::MemeType), vec!["tts-brainrot"]);
        assert_eq!(values(&tag("jumpscare"), Facet::MemeType), vec!["scare"]);
    }

    #[test]
    fn valorant_agent_and_line_type() {
        let t = tag("Jett ultimate - Blade Storm");
        assert_eq!(values(&t, Facet::Agent), vec!["jett"]);
        assert_eq!(values(&t, Facet::Role), vec!["duelist"]);
        assert_eq!(values(&t, Facet::Category), vec!["valorant"]);
        assert_eq!(values(&t, Facet::LineType), vec!["ultimate"]);
        assert!(values(&t, Facet::MemeType).is_empty());

        let k = tag("KAY/O ace");
        assert_eq!(values(&k, Facet::Agent), vec!["kay-o"]);
        assert_eq!(values(&k, Facet::Role), vec!["initiator"]);
        assert_eq!(values(&k, Facet::LineType), vec!["ace-clutch"]);

        let e = tag("sova enemy ult");
        assert_eq!(values(&e, Facet::LineType), vec!["ultimate-enemy"]);
    }

    #[test]
    fn ambiguous_agent_names_need_context() {
        assert!(values(&tag("fade out whoosh"), Facet::Agent).is_empty());
        assert_eq!(values(&tag("fade out whoosh"), Facet::Category), vec!["sfx"]);
        assert_eq!(values(&tag("valorant fade ult"), Facet::Agent), vec!["fade"]);
        assert_eq!(values(&tag("sage ultimate"), Facet::Agent), vec!["sage"]);
    }

    #[test]
    fn explicit_category_is_kept() {
        let mut existing = BTreeMap::new();
        existing.insert(Facet::Category, vec!["custom".to_string()]);
        let auto = auto_tag("vine boom", "local", &existing);
        let mut tags = existing.clone();
        merge(&mut tags, auto.tags);
        assert_eq!(tags[&Facet::Category], vec!["custom".to_string()]);
        assert!(tags[&Facet::MemeType].contains(&"reaction".to_string()));
    }

    #[test]
    fn content_rating_heuristic() {
        assert_eq!(tag("what the fuck").content_rating, ContentRating::Explicit);
        assert_eq!(tag("MotherFucker").content_rating, ContentRating::Explicit);
        assert_eq!(tag("damn son").content_rating, ContentRating::Mild);
        assert_eq!(tag("cockroach").content_rating, ContentRating::Clean);
        assert_eq!(tag("bruh").content_rating, ContentRating::Clean);
    }

    #[test]
    fn loudness_heuristic() {
        assert_eq!(tag("bruh EARRAPE").loudness, Some(LoudnessProfile::EarRape));
        assert_eq!(tag("ear rape airhorn").loudness, Some(LoudnessProfile::EarRape));
        assert_eq!(tag("bass boosted bruh").loudness, Some(LoudnessProfile::Loud));
        assert_eq!(tag("bruh").loudness, None);
    }

    #[test]
    fn languages() {
        assert_eq!(values(&tag("hindi meme bhai"), Facet::Language), vec!["hi"]);
        let t = tag("reyna kill japanese");
        assert!(values(&t, Facet::LineType).contains(&"localized"));
        assert!(values(&t, Facet::LineType).contains(&"kill"));
    }

    #[test]
    fn every_value_is_a_taxonomy_id() {
        let tax = taxonomy();
        let known = |f: Facet, v: &str| tax.iter().any(|d| d.facet == f && d.values.iter().any(|x| x.id == v));
        for (meme, _, mood) in MEME_RULES {
            assert!(known(Facet::MemeType, meme), "{meme}");
            if let Some(m) = mood {
                assert!(known(Facet::Mood, m), "{m}");
            }
        }
        for (mood, _) in MOOD_RULES {
            assert!(known(Facet::Mood, mood), "{mood}");
        }
        for (line, _) in LINE_RULES {
            assert!(known(Facet::LineType, line), "{line}");
        }
        assert!(known(Facet::LineType, "localized"));
        for (lang, _) in LANGUAGE_RULES {
            assert!(known(Facet::Language, lang), "{lang}");
        }
        for c in ["valorant", "memes", "sfx"] {
            assert!(known(Facet::Category, c));
        }
        assert!(known(Facet::Era, "vine-era"));
        assert!(known(Facet::Agent, "announcer"));
        for (id, _, role) in VALORANT_AGENTS {
            assert!(known(Facet::Agent, id));
            assert!(known(Facet::Role, role));
        }
    }
}
