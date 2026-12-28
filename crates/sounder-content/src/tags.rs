//! Tag suggestions for imported clips: source default tags + keyword rules on the title/tags.
//!
//! Only stored facets are produced (never `length`, `source`, `license` …). Single-valued facets
//! (`category`, `era`) hold at most one value; the others are de-duplicated lists.

use std::collections::BTreeMap;

use sounder_model::{Facet, ValorantAgent};

/// Keyword → (facet, value). Keywords are matched as whole words on normalised text
/// (lower-case, apostrophes removed, other punctuation → spaces).
const MEME_RULES: &[(&[&str], Facet, &str)] = &[
    (&["vine boom", "bruh", "metal pipe", "faaah", "faah", "taco bell", "dun dun", "boom"], Facet::MemeType, "reaction"),
    (&["sad", "violin", "fail", "trombone", "moye moye", "wah wah", "price is right", "womp womp"], Facet::MemeType, "fail-sad"),
    (&["airhorn", "air horn", "mlg", "sheesh", "lets go", "letsgo", "mission passed", "hype", "victory", "yeet"], Facet::MemeType, "hype-victory"),
    (&["emotional damage", "skill issue", "roast", "get rekt", "noob", "ez"], Facet::MemeType, "taunt-roast"),
    (&["inception", "bwaaa", "suspense", "tension", "think music", "jeopardy", "role reveal", "dramatic"], Facet::MemeType, "suspense"),
    (&["huh", "what the dog doin", "bing chilling", "confused", "wat"], Facet::MemeType, "confusion-absurd"),
    (&["yay", "aww", "uwu", "cute", "wholesome", "kids cheer"], Facet::MemeType, "wholesome"),
    (&["jumpscare", "jump scare", "scream", "scary", "fnaf", "horror"], Facet::MemeType, "scare"),
    (&["bass boosted", "earrape", "ear rape", "distorted"], Facet::MemeType, "bass-boosted"),
    (&["phonk", "rizz", "sting", "edit audio", "remix", "funk"], Facet::MemeType, "music-sting"),
    (&["movie", "inevitable", "to be continued", "thanos", "sitcom", "tv show"], Facet::MemeType, "movie-tv"),
    (&["anime", "nani", "ara ara", "omae wa", "yamete", "kawaii"], Facet::MemeType, "anime"),
    (&["minecraft", "roblox", "mario", "gta", "wasted", "among us", "metal gear", "fortnite", "zelda", "game over", "oof"], Facet::MemeType, "gaming"),
    (&["bhai", "baap", "yaad", "moye", "matlab", "desi", "bollywood", "arre"], Facet::MemeType, "regional-desi"),
    (&["que isso", "ay no", "brasil", "brazil", "latam", "pinoy"], Facet::MemeType, "regional-other"),
    (&["skibidi", "tts", "brainrot", "ohio", "gyatt", "sigma", "fanum"], Facet::MemeType, "tts-brainrot"),
    (&["road work ahead", "what are those", "vine"], Facet::MemeType, "vine-classic"),
];

const MOOD_RULES: &[(&[&str], Facet, &str)] = &[
    (&["airhorn", "mlg", "sheesh", "lets go", "hype", "phonk", "victory"], Facet::Mood, "hype"),
    (&["funny", "lol", "lmao", "bruh", "meme"], Facet::Mood, "funny"),
    (&["sad", "violin", "trombone", "moye moye", "fail", "cry", "crying"], Facet::Mood, "sad"),
    (&["rage", "angry", "mad", "furious"], Facet::Mood, "rage"),
    (&["wholesome", "yay", "aww", "cute"], Facet::Mood, "wholesome"),
    (&["cringe"], Facet::Mood, "cringe"),
    (&["scream", "jumpscare", "scary", "horror", "fnaf"], Facet::Mood, "scary"),
    (&["sarcastic", "sarcasm"], Facet::Mood, "sarcastic"),
    (&["skill issue", "ez", "noob", "emotional damage", "get rekt", "toxic"], Facet::Mood, "toxic-lite"),
];

const LANGUAGE_RULES: &[(&[&str], Facet, &str)] = &[
    (&["hindi", "desi", "bollywood"], Facet::Language, "hi"),
    (&["tamil", "kollywood"], Facet::Language, "ta"),
    (&["telugu", "tollywood"], Facet::Language, "te"),
    (&["spanish", "espanol", "latino"], Facet::Language, "es"),
    (&["brasil", "brazil", "brazilian", "portuguese"], Facet::Language, "pt-br"),
    (&["japanese"], Facet::Language, "ja"),
    (&["korean"], Facet::Language, "ko"),
    (&["arabic"], Facet::Language, "ar"),
    (&["turkish"], Facet::Language, "tr"),
    (&["russian"], Facet::Language, "ru"),
    (&["filipino", "tagalog", "pinoy"], Facet::Language, "fil"),
];

const ERA_RULES: &[(&[&str], Facet, &str)] = &[(&["vine"], Facet::Era, "vine-era")];

/// Valorant-only rules (applied when the text or defaults are about Valorant).
const VALORANT_RULES: &[(&[&str], Facet, &str)] = &[
    (&["ult", "ultimate"], Facet::LineType, "ultimate"),
    (&["enemy ult", "enemy ultimate"], Facet::LineType, "ultimate-enemy"),
    (&["ace", "clutch"], Facet::LineType, "ace-clutch"),
    (&["spike", "plant", "planted", "defuse", "defused"], Facet::LineType, "spike"),
    (&["first blood", "double kill", "triple kill", "quadra kill", "kill", "kills"], Facet::LineType, "kill"),
    (&["lock in", "lockin", "locked in", "agent select"], Facet::LineType, "select-lock-in"),
    (&["round start", "buy phase"], Facet::LineType, "round-start"),
    (&["last round", "match point", "switching sides", "announcer"], Facet::LineType, "announcer-system"),
    (&["victory", "defeat", "match end"], Facet::LineType, "match-end"),
    (&["voice line interaction", "interaction", "interactions"], Facet::LineType, "agent-interaction"),
    (&["announcer"], Facet::Agent, "announcer"),
];

/// Pad + normalise text for whole-word matching.
fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push(' ');
    for ch in text.chars() {
        if ch == '\'' || ch == '’' || ch == '`' {
            continue;
        }
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    if !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

fn has_word(text: &str, phrase: &str) -> bool {
    let norm = normalize(phrase);
    norm.trim().len() >= 2 && text.contains(&norm)
}

fn push_unique(map: &mut BTreeMap<Facet, Vec<String>>, facet: Facet, value: &str) {
    let list = map.entry(facet).or_default();
    if !list.iter().any(|v| v == value) {
        list.push(value.to_string());
    }
}

fn single_valued(f: Facet) -> bool {
    matches!(f, Facet::Category | Facet::Era)
}

/// Suggest tags for a clip.
///
/// * `defaults` — the source's `defaultTags` (derived facets are ignored);
/// * `title` / `keywords` — clip title and extra keywords (e.g. Freesound tags);
/// * `agents` — Valorant agents for name/ability matching (only applied in a Valorant context:
///   the text mentions Valorant/Valo or the defaults' category is `valorant`).
///
/// Keyword values override the defaults for single-valued facets and are appended for the others.
/// Category: Valorant context → `valorant`; else the default category; else `memes` when a meme
/// type was recognised.
pub fn suggest_tags(
    defaults: &BTreeMap<Facet, Vec<String>>,
    title: Option<&str>,
    keywords: &[String],
    agents: &[ValorantAgent],
) -> BTreeMap<Facet, Vec<String>> {
    let mut joined = title.unwrap_or("").to_string();
    for k in keywords {
        joined.push(' ');
        joined.push_str(k);
    }
    let text = normalize(&joined);

    let default_category = defaults.get(&Facet::Category).and_then(|v| v.first()).map(String::as_str);
    let valorant = default_category == Some("valorant") || has_word(&text, "valorant") || has_word(&text, "valo");

    let mut found: BTreeMap<Facet, Vec<String>> = BTreeMap::new();
    let apply = |rules: &[(&[&str], Facet, &str)], found: &mut BTreeMap<Facet, Vec<String>>| {
        for (words, facet, value) in rules {
            if words.iter().any(|w| has_word(&text, w)) {
                push_unique(found, *facet, value);
            }
        }
    };
    if !valorant {
        apply(MEME_RULES, &mut found);
    }
    apply(MOOD_RULES, &mut found);
    apply(LANGUAGE_RULES, &mut found);
    apply(ERA_RULES, &mut found);
    if valorant {
        apply(VALORANT_RULES, &mut found);
        for agent in agents {
            let names = [agent.name.clone(), agent.name.replace(['/', '-'], "")];
            let by_name = names.iter().any(|n| n.chars().count() >= 3 && has_word(&text, n));
            let ability = agent.abilities.iter().find(|a| a.name.chars().count() >= 4 && has_word(&text, &a.name));
            if by_name || ability.is_some() {
                push_unique(&mut found, Facet::Agent, &agent.id);
                if !agent.role.is_empty() {
                    push_unique(&mut found, Facet::Role, &agent.role);
                }
            }
            if let Some(a) = ability {
                let line = if a.slot.eq_ignore_ascii_case("ultimate") { "ultimate" } else { "ability-callout" };
                push_unique(&mut found, Facet::LineType, line);
            }
        }
    }

    // Merge with defaults.
    let mut out: BTreeMap<Facet, Vec<String>> = BTreeMap::new();
    for (facet, values) in defaults {
        if facet.is_derived() {
            continue;
        }
        for v in values.iter().map(|v| v.trim()).filter(|v| !v.is_empty()) {
            if single_valued(*facet) {
                out.insert(*facet, vec![v.to_string()]);
                break;
            }
            push_unique(&mut out, *facet, v);
        }
    }
    for (facet, values) in found {
        if single_valued(facet) {
            if let Some(v) = values.first() {
                out.insert(facet, vec![v.clone()]);
            }
        } else {
            for v in &values {
                push_unique(&mut out, facet, v);
            }
        }
    }
    let category = if valorant {
        Some("valorant")
    } else if let Some(c) = default_category {
        Some(c)
    } else if out.contains_key(&Facet::MemeType) {
        Some("memes")
    } else {
        None
    };
    if let Some(c) = category {
        out.insert(Facet::Category, vec![c.to_string()]);
    }
    out.retain(|_, v| !v.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sounder_model::AgentAbility;

    fn jett() -> ValorantAgent {
        ValorantAgent {
            id: "jett".into(),
            name: "Jett".into(),
            role: "duelist".into(),
            uuid: None,
            icon_url: None,
            abilities: vec![AgentAbility { slot: "Ultimate".into(), name: "Blade Storm".into() }],
        }
    }

    fn kayo() -> ValorantAgent {
        ValorantAgent { id: "kay-o".into(), name: "KAY/O".into(), role: "initiator".into(), uuid: None, icon_url: None, abilities: vec![] }
    }

    fn tags(pairs: &[(Facet, &[&str])]) -> BTreeMap<Facet, Vec<String>> {
        pairs.iter().map(|(f, v)| (*f, v.iter().map(|s| s.to_string()).collect())).collect()
    }

    #[test]
    fn meme_keywords() {
        let t = suggest_tags(&BTreeMap::new(), Some("Sad Violin (Bass Boosted)"), &[], &[]);
        assert_eq!(t[&Facet::Category], ["memes"]);
        assert!(t[&Facet::MemeType].contains(&"fail-sad".to_string()));
        assert!(t[&Facet::MemeType].contains(&"bass-boosted".to_string()));
        assert_eq!(t[&Facet::Mood], ["sad"]);
    }

    #[test]
    fn words_not_substrings() {
        // "boomerang" must not match "boom", "ezra" must not match "ez".
        let t = suggest_tags(&BTreeMap::new(), Some("Boomerang Ezra"), &[], &[]);
        assert!(t.is_empty(), "{t:?}");
    }

    #[test]
    fn defaults_merge_and_single_valued_override() {
        let defaults = tags(&[(Facet::Category, &["sfx"]), (Facet::Era, &["classic"]), (Facet::Mood, &["funny"]), (Facet::Source, &["x"])]);
        let t = suggest_tags(&defaults, Some("vine thud"), &["sad".to_string()], &[]);
        assert_eq!(t[&Facet::Category], ["sfx"]);
        assert_eq!(t[&Facet::Era], ["vine-era"]);
        assert_eq!(t[&Facet::Mood], ["funny", "sad"]);
        assert!(!t.contains_key(&Facet::Source));
    }

    #[test]
    fn valorant_context_adds_agent_and_role() {
        let agents = [jett(), kayo()];
        let t = suggest_tags(&BTreeMap::new(), Some("Valorant Jett ult voice line"), &[], &agents);
        assert_eq!(t[&Facet::Category], ["valorant"]);
        assert_eq!(t[&Facet::Agent], ["jett"]);
        assert_eq!(t[&Facet::Role], ["duelist"]);
        assert_eq!(t[&Facet::LineType], ["ultimate"]);
        assert!(!t.contains_key(&Facet::MemeType));

        let defaults = tags(&[(Facet::Category, &["valorant"])]);
        let t = suggest_tags(&defaults, Some("KAY/O NULL/cmd"), &[], &agents);
        assert_eq!(t[&Facet::Agent], ["kay-o"]);
        let t = suggest_tags(&defaults, Some("Blade Storm activation"), &[], &agents);
        assert_eq!(t[&Facet::Agent], ["jett"]);
        assert_eq!(t[&Facet::LineType], ["ultimate"]);

        // Agent names don't count outside a Valorant context.
        let t = suggest_tags(&BTreeMap::new(), Some("Jett plane takeoff"), &[], &agents);
        assert!(!t.contains_key(&Facet::Agent));
    }
}
