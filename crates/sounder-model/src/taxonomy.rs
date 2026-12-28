//! Filter facets and their vocabularies (PRD §4.5, §8.1, §8.2).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A filterable dimension of a clip.
///
/// *Stored* facets are tags saved on the clip. *Derived* facets are computed from clip fields
/// (duration, loudness profile, provenance, rating, favorite/hotkey status) and never stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum Facet {
    // ---- stored ----
    Category,
    MemeType,
    Mood,
    /// Valorant agent id (lower-kebab of the display name, e.g. `kay-o`), plus `announcer`, `system`.
    Agent,
    /// Valorant role: duelist, initiator, controller, sentinel.
    Role,
    LineType,
    Language,
    Era,
    /// Free-form user tags.
    Custom,
    // ---- derived ----
    /// micro (<1 s), short (1–3 s), medium (3–8 s), long (>8 s) — from `Clip::duration_ms`.
    Length,
    /// From `Clip::loudness_profile`.
    Loudness,
    /// From `Provenance::source_id`.
    Source,
    /// From `Provenance::license`.
    License,
    /// From `Clip::content_rating`.
    ContentRating,
    /// favorite, has-hotkey, on-deck, recently-added (7 days), never-played.
    Status,
}

impl Facet {
    pub const ALL: [Facet; 15] = [
        Facet::Category,
        Facet::MemeType,
        Facet::Mood,
        Facet::Agent,
        Facet::Role,
        Facet::LineType,
        Facet::Language,
        Facet::Era,
        Facet::Custom,
        Facet::Length,
        Facet::Loudness,
        Facet::Source,
        Facet::License,
        Facet::ContentRating,
        Facet::Status,
    ];

    pub fn is_derived(self) -> bool {
        matches!(
            self,
            Facet::Length | Facet::Loudness | Facet::Source | Facet::License | Facet::ContentRating | Facet::Status
        )
    }

    /// The camelCase key used in JSON and in SQLite rows.
    pub fn key(self) -> &'static str {
        match self {
            Facet::Category => "category",
            Facet::MemeType => "memeType",
            Facet::Mood => "mood",
            Facet::Agent => "agent",
            Facet::Role => "role",
            Facet::LineType => "lineType",
            Facet::Language => "language",
            Facet::Era => "era",
            Facet::Custom => "custom",
            Facet::Length => "length",
            Facet::Loudness => "loudness",
            Facet::Source => "source",
            Facet::License => "license",
            Facet::ContentRating => "contentRating",
            Facet::Status => "status",
        }
    }

    pub fn from_key(key: &str) -> Option<Facet> {
        Facet::ALL.into_iter().find(|f| f.key() == key)
    }
}

/// Describes one facet for filter UIs (desktop + deck).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct FacetDef {
    pub facet: Facet,
    pub label: String,
    pub derived: bool,
    /// Whether a clip may carry several values of this facet.
    pub multi: bool,
    /// Only show this facet when `category` filter includes one of these values (empty = always).
    pub shown_for_categories: Vec<String>,
    pub values: Vec<FacetValue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct FacetValue {
    pub id: String,
    pub label: String,
    pub emoji: Option<String>,
    pub description: Option<String>,
    /// Hidden from filter UIs unless the matching visibility setting is on (ear-rape, explicit).
    pub hidden_by_default: bool,
}

fn v(id: &str, label: &str, emoji: &str, description: &str) -> FacetValue {
    FacetValue {
        id: id.into(),
        label: label.into(),
        emoji: (!emoji.is_empty()).then(|| emoji.into()),
        description: (!description.is_empty()).then(|| description.into()),
        hidden_by_default: false,
    }
}

fn hidden(mut fv: FacetValue) -> FacetValue {
    fv.hidden_by_default = true;
    fv
}

fn def(facet: Facet, label: &str, multi: bool, shown_for: &[&str], values: Vec<FacetValue>) -> FacetDef {
    FacetDef {
        facet,
        label: label.into(),
        derived: facet.is_derived(),
        multi,
        shown_for_categories: shown_for.iter().map(|s| s.to_string()).collect(),
        values,
    }
}

/// Valorant agents known at build time: (id, display name, role id).
/// The content crate refreshes this from valorant-api.com at runtime; this list is the offline fallback.
pub const VALORANT_AGENTS: &[(&str, &str, &str)] = &[
    ("astra", "Astra", "controller"),
    ("breach", "Breach", "initiator"),
    ("brimstone", "Brimstone", "controller"),
    ("chamber", "Chamber", "sentinel"),
    ("clove", "Clove", "controller"),
    ("cypher", "Cypher", "sentinel"),
    ("deadlock", "Deadlock", "sentinel"),
    ("fade", "Fade", "initiator"),
    ("gekko", "Gekko", "initiator"),
    ("harbor", "Harbor", "controller"),
    ("hush", "Hush", "duelist"),
    ("iso", "Iso", "duelist"),
    ("jett", "Jett", "duelist"),
    ("kay-o", "KAY/O", "initiator"),
    ("killjoy", "Killjoy", "sentinel"),
    ("miks", "Miks", "controller"),
    ("neon", "Neon", "duelist"),
    ("omen", "Omen", "controller"),
    ("phoenix", "Phoenix", "duelist"),
    ("raze", "Raze", "duelist"),
    ("reyna", "Reyna", "duelist"),
    ("sage", "Sage", "sentinel"),
    ("skye", "Skye", "initiator"),
    ("sova", "Sova", "initiator"),
    ("tejo", "Tejo", "initiator"),
    ("veto", "Veto", "sentinel"),
    ("viper", "Viper", "controller"),
    ("vyse", "Vyse", "sentinel"),
    ("waylay", "Waylay", "duelist"),
    ("yoru", "Yoru", "duelist"),
];

/// Turn an agent display name into its facet id (`"KAY/O"` -> `"kay-o"`).
pub fn agent_id_from_name(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Built-in taxonomy. `agents` overrides the agent list (pass the runtime list from valorant-api.com),
/// otherwise [`VALORANT_AGENTS`] is used.
pub fn taxonomy_with_agents(agents: Option<&[(String, String, String)]>) -> Vec<FacetDef> {
    let agent_values: Vec<FacetValue> = match agents {
        Some(list) => list.iter().map(|(id, name, _)| v(id, name, "", "")).collect(),
        None => VALORANT_AGENTS.iter().map(|(id, name, _)| v(id, name, "", "")).collect(),
    };
    let mut agent_values = agent_values;
    agent_values.push(v("announcer", "Announcer", "📢", "Non-agent game voice"));
    agent_values.push(v("system", "System / UI", "🖥️", "Menu, round and UI sounds"));

    vec![
        def(Facet::Category, "Category", false, &[], vec![
            v("memes", "Memes", "😂", ""),
            v("valorant", "Valorant", "🎯", ""),
            v("gaming", "Gaming (other)", "🎮", ""),
            v("sfx", "SFX", "💥", ""),
            v("music-stings", "Music Stings", "🎵", ""),
            v("movie-tv", "Movie / TV", "🎬", ""),
            v("anime", "Anime", "🍥", ""),
            v("custom", "Custom", "⭐", ""),
        ]),
        def(Facet::MemeType, "Meme type", true, &["memes"], vec![
            v("reaction", "Reaction / Impact", "💥", "Punctuation sounds: vine boom, bruh, metal pipe"),
            v("fail-sad", "Fail / Sad", "😭", "Sad violin, fail horn, moye moye"),
            v("hype-victory", "Hype / Victory", "🔥", "Airhorn, let's gooo, sheesh"),
            v("taunt-roast", "Taunt / Roast", "😏", "Emotional damage, skill issue"),
            v("suspense", "Suspense / Tension", "😰", "Inception BWAAA, think music"),
            v("confusion-absurd", "Confusion / Absurd", "❓", "Non-sequiturs: huh?, bing chilling"),
            v("wholesome", "Wholesome / Cute", "🥰", "Yay, aww, uwu"),
            v("scare", "Scare / Jump", "👻", "Short loud surprises (always limited)"),
            hidden(v("bass-boosted", "Bass-boosted / Distorted", "🔊", "Intentionally loud versions")),
            v("music-sting", "Music sting / Edit audio", "🎵", "Phonk drops, rizz music"),
            v("movie-tv", "Movie / TV quote", "🎬", "Recognizable lines"),
            v("anime", "Anime", "🍥", "Nani?!, ara ara"),
            v("gaming", "Gaming (non-Valorant)", "🎮", "Minecraft oof, Mario coin, Wasted"),
            v("regional-desi", "Regional / Desi", "🇮🇳", "India-specific trends"),
            v("regional-other", "Regional / Other", "🌍", "LATAM, BR, PH, Arabic, Turkish"),
            v("tts-brainrot", "TTS / Brainrot", "🧠", "TikTok TTS and Gen-Alpha slang"),
            v("vine-classic", "Vine classic", "🌿", "2013–2017 vine audio"),
        ]),
        def(Facet::Mood, "Mood", true, &[], vec![
            v("hype", "Hype", "🔥", ""),
            v("funny", "Funny", "😂", ""),
            v("sad", "Sad", "😢", ""),
            v("rage", "Rage", "😡", ""),
            v("wholesome", "Wholesome", "🥰", ""),
            v("cringe", "Cringe", "😬", ""),
            v("scary", "Scary", "😱", ""),
            v("sarcastic", "Sarcastic", "🙄", ""),
            v("toxic-lite", "Toxic-lite", "☠️", ""),
        ]),
        def(Facet::Agent, "Valorant agent", true, &["valorant"], agent_values),
        def(Facet::Role, "Valorant role", true, &["valorant"], vec![
            v("duelist", "Duelist", "⚔️", ""),
            v("initiator", "Initiator", "🔎", ""),
            v("controller", "Controller", "🌫️", ""),
            v("sentinel", "Sentinel", "🛡️", ""),
        ]),
        def(Facet::LineType, "Valorant line type", true, &["valorant"], vec![
            v("ultimate", "Ultimate", "💫", "Ult activation lines (friendly)"),
            v("ultimate-enemy", "Ultimate – Enemy", "⚠️", "What the enemy team hears"),
            v("ability-callout", "Ability callout", "📣", "Flash, smoke, wall callouts"),
            v("kill", "Kill / Multi-kill", "🎯", "First blood, double, triple, quad"),
            v("ace-clutch", "Ace / Clutch", "🏆", ""),
            v("spike", "Spike", "💣", "Plant, defuse, spike-down callouts"),
            v("round-start", "Round start / Buy phase", "🛒", ""),
            v("agent-interaction", "Agent interaction", "🗨️", "Lines between specific agents"),
            v("match-end", "Match start / Victory / Defeat", "🏁", ""),
            v("select-lock-in", "Select / Lock-in", "🔒", "Agent-select quote"),
            v("announcer-system", "Announcer & System", "📢", "Last round, match point, switching sides"),
            v("sfx", "SFX (non-voice)", "🔫", "Spike beeps, Operator shot, footsteps"),
            v("localized", "Localized VO", "🌐", "Same lines in another language"),
        ]),
        def(Facet::Language, "Language / Region", true, &[], vec![
            v("en", "English", "", ""),
            v("hi", "Hindi", "", ""),
            v("ta", "Tamil", "", ""),
            v("te", "Telugu", "", ""),
            v("es", "Spanish", "", ""),
            v("pt-br", "Portuguese (BR)", "", ""),
            v("ja", "Japanese", "", ""),
            v("ko", "Korean", "", ""),
            v("ar", "Arabic", "", ""),
            v("tr", "Turkish", "", ""),
            v("ru", "Russian", "", ""),
            v("fil", "Filipino", "", ""),
            v("other", "Other", "", ""),
        ]),
        def(Facet::Era, "Era / Trend", false, &[], vec![
            v("trending", "Trending now", "📈", "Last 30 days"),
            v("2020s", "2020s", "", ""),
            v("vine-era", "Vine era (2013–2017)", "🌿", ""),
            v("classic", "Classic / Evergreen", "🏛️", ""),
        ]),
        def(Facet::Custom, "Tags", true, &[], vec![]),
        def(Facet::Length, "Length", false, &[], vec![
            v("micro", "Micro (<1s)", "", ""),
            v("short", "Short (1–3s)", "", ""),
            v("medium", "Medium (3–8s)", "", ""),
            v("long", "Long (>8s)", "", ""),
        ]),
        def(Facet::Loudness, "Loudness", false, &[], vec![
            v("normal", "Normal", "", ""),
            v("loud", "Loud / Bass-boosted", "", ""),
            hidden(v("ear-rape", "Ear-rape", "", "Hidden unless enabled in settings")),
        ]),
        def(Facet::Source, "Source", false, &[], vec![
            v("starter-pack", "Sounder Starter Pack", "", ""),
            v("local", "Local file", "", ""),
            v("myinstants", "Myinstants", "", ""),
            v("101soundboards", "101soundboards", "", ""),
            v("voicy", "Voicy", "", ""),
            v("blerp", "Blerp", "", ""),
            v("voicemod-tuna", "Voicemod Tuna", "", ""),
            v("freesound", "Freesound", "", ""),
            v("pixabay", "Pixabay", "", ""),
            v("tiktok", "TikTok", "", ""),
            v("youtube", "YouTube", "", ""),
            v("instagram", "Instagram", "", ""),
            v("reddit", "Reddit", "", ""),
            v("x", "X (Twitter)", "", ""),
            v("valorant-wiki", "Valorant Wiki", "", ""),
            v("valorant-api", "valorant-api.com", "", ""),
            v("sounds-resource", "The Sounds Resource", "", ""),
            v("youtube-valorant-voice-lines", "YouTube (Valorant voice lines)", "", ""),
            v("valorant-youtube", "VALORANT (official YouTube)", "", ""),
            v("url", "Other URL", "", ""),
            v("pack", "Imported pack", "", ""),
        ]),
        def(Facet::License, "License", false, &[], vec![
            v("cc0", "CC0", "", ""),
            v("ccBy", "CC-BY", "", ""),
            v("ccByNc", "CC-BY-NC", "", ""),
            v("pixabay", "Pixabay License", "", ""),
            v("generated", "Generated (CC0)", "", ""),
            v("personalUse", "Personal-use import", "", ""),
            v("unknown", "Unknown", "", ""),
        ]),
        def(Facet::ContentRating, "Content safety", false, &[], vec![
            v("clean", "Clean", "", ""),
            v("mild", "Mild language", "", ""),
            hidden(v("explicit", "Explicit / NSFW", "", "Hidden unless enabled in settings")),
        ]),
        def(Facet::Status, "Status", true, &[], vec![
            v("favorite", "Favorite", "★", ""),
            v("has-hotkey", "Has hotkey", "⌨️", ""),
            v("on-deck", "On deck", "📱", ""),
            v("recently-added", "Recently added", "🆕", "Last 7 days"),
            v("never-played", "Never played", "", ""),
            v("misleading", "Gameplay-misleading", "⚠️", "Fair-play flagged clips"),
        ]),
    ]
}

pub fn taxonomy() -> Vec<FacetDef> {
    taxonomy_with_agents(None)
}

/// Length bucket id for a duration (see [`Facet::Length`]).
pub fn length_bucket(duration_ms: u32) -> &'static str {
    match duration_ms {
        0..=999 => "micro",
        1000..=2999 => "short",
        3000..=8000 => "medium",
        _ => "long",
    }
}
