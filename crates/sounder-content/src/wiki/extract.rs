//! Voice lines from a quotes page's HTML, in document order.
//!
//! The page lists lines under h2–h6 section headings. Each line is an audio button
//! (`<span class="audio-button"><audio data-src="…/File.mp3/revision/latest?cb=…">`) followed by the
//! transcript, inside a list item or a table cell. A list item can hold several takes of the same
//! line: several buttons followed by one transcript.
//!
//! Only `<audio>` elements count (thumbnails carry `data-src` too), only URLs under the allowed
//! audio prefix are kept, and every URL appears once.

use std::collections::{HashMap, HashSet};

use sounder_model::VoiceLine;
use url::Url;

use super::dom::{Dom, Kind, NodeId};
use crate::files::{audio_extension, percent_decode, title_from_file_name};

/// Elements that hold one line (button + transcript).
const CONTAINERS: &[&str] = &["li", "td", "th", "dd", "dt", "p", "blockquote"];
/// Never part of a transcript.
const SKIP_ELEMENTS: &[&str] = &["sup", "script", "style", "img", "source", "noscript", "ul", "ol", "dl", "table", "figure"];
const SKIP_CLASSES: &[&str] = &["mw-editsection", "reference", "mw-ref", "noprint", "mw-cite-backlink"];

/// (lineType value, phrases) matched against one section heading, deepest heading first.
const SECTION_RULES: &[(&str, &[&str])] = &[
    ("agent-interaction", &["interaction", "interactions"]),
    ("select-lock-in", &["agent selected", "agent select", "agent unlocked", "lock in", "locked in"]),
    ("spike", &["spike"]),
    ("ace-clutch", &["ace", "clutch", "flawless", "thrifty"]),
    ("kill", &["kill", "kills", "headshot", "melee", "multikill", "triple", "quadra", "first blood"]),
    ("match-end", &["match end", "match win", "match won", "match lost", "match start", "match mvp", "runner up", "victory", "defeat"]),
    ("round-start", &["buy phase", "round start", "shop", "barrier down", "match point", "last round in the half"]),
];

/// Lower-case alphanumeric words (`"Agent-specific Interactions"` → `agent specific interactions`).
pub(crate) fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

fn has_phrase(words: &[String], phrase: &str) -> bool {
    let needle: Vec<&str> = phrase.split(' ').collect();
    !needle.is_empty() && words.windows(needle.len()).any(|w| w.iter().zip(&needle).all(|(a, b)| a == b))
}

/// The `lineType` facet value for a line under `section` (outermost heading first).
///
/// Under *Abilities*, lines of the agent's ultimate are `ultimate` (or `ultimate-enemy` below an
/// "Enemy …" heading) and every other ability is `ability-callout`. Elsewhere the deepest heading
/// that matches [`SECTION_RULES`] wins (Kill → Headshot is `kill`; Radio Commands has none).
pub(crate) fn line_type(section: &[String], ultimate: Option<&str>) -> Option<&'static str> {
    let segments: Vec<Vec<String>> = section.iter().map(|s| words(s)).collect();
    let in_abilities = segments.first().is_some_and(|w| has_phrase(w, "abilities") || has_phrase(w, "ability"));
    if in_abilities {
        let ult = ultimate.map(words).filter(|w| !w.is_empty()).map(|w| w.join(" "));
        let ult_at = segments.iter().position(|w| has_phrase(w, "ultimate") || ult.as_deref().is_some_and(|u| has_phrase(w, u)));
        return Some(match ult_at {
            Some(at) if segments[at + 1..].iter().any(|w| has_phrase(w, "enemy")) => "ultimate-enemy",
            Some(_) => "ultimate",
            None => "ability-callout",
        });
    }
    segments.iter().rev().find_map(|w| SECTION_RULES.iter().find(|(_, phrases)| phrases.iter().any(|p| has_phrase(w, p))).map(|(t, _)| *t))
}

/// When the ultimate's name is unknown: the ability whose subsections include an "Enemy …" one
/// (only ultimates have lines for the enemy team). The last such ability wins.
pub(crate) fn guess_ultimate(sections: &[Vec<String>]) -> Option<String> {
    sections
        .iter()
        .rev()
        .find(|s| s.len() >= 3 && has_phrase(&words(&s[0]), "abilities") && s[2..].iter().any(|h| has_phrase(&words(h), "enemy")))
        .map(|s| s[1].clone())
}

/// Absolute URL of `raw` against `base`, without query or fragment (the wiki's `?cb=` cache-buster).
pub(crate) fn canonical_url(raw: &str, base: &Url) -> Option<Url> {
    let mut url = base.join(raw.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    url.set_query(None);
    url.set_fragment(None);
    Some(url)
}

/// The audio file name in a wiki file URL (`…/a/ab/JettPick.mp3/revision/latest` → `JettPick.mp3`).
pub(crate) fn audio_file_name(url: &Url) -> Option<String> {
    url.path_segments()?.map(percent_decode).rfind(|s| audio_extension(s).is_some())
}

/// Is `url` an audio file under `prefix` (an absolute URL ending in `/`)?
pub(crate) fn is_allowed_audio(url: &Url, prefix: &str) -> bool {
    !prefix.is_empty() && prefix.ends_with('/') && url.as_str().starts_with(prefix) && audio_file_name(url).is_some()
}

/// Remove one pair of quotes around the whole text (`"Watch this!"`), but not from
/// `"One." *laughs* "Two."`.
fn strip_outer_quotes(s: &str) -> &str {
    for (open, close) in [('"', '"'), ('“', '”'), ('„', '“'), ('«', '»')] {
        if s.chars().count() >= 2 && s.starts_with(open) && s.ends_with(close) {
            let inner = &s[open.len_utf8()..s.len() - close.len_utf8()];
            if !inner.contains(open) && !inner.contains(close) {
                return inner.trim();
            }
        }
    }
    s
}

/// Words of a CamelCase file title (`JettUpdraftCast1` → `Jett Updraft Cast 1`,
/// `KAYOFragKill` → `KAYO Frag Kill`).
pub(crate) fn split_camel(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() + 8);
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            let boundary = (prev.is_lowercase() && c.is_uppercase())
                || (prev.is_uppercase() && c.is_uppercase() && next_lower)
                || (prev.is_alphabetic() && c.is_ascii_digit())
                || (prev.is_ascii_digit() && c.is_alphabetic());
            if boundary && !out.ends_with(' ') {
                out.push(' ');
            }
        }
        out.push(c);
    }
    out
}

fn clean_transcript(raw: &str) -> Option<String> {
    let text = crate::html::collapse_ws(raw);
    let text = strip_outer_quotes(text.trim().trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '–' | '—' | '|' | ':')));
    (!text.is_empty()).then(|| text.to_string())
}

/// Result of [`extract_lines`].
#[derive(Debug, Default)]
pub(crate) struct Extracted {
    pub lines: Vec<VoiceLine>,
    /// `<audio>` elements on the page (accepted or not): lines = 0 but audio > 0 means the
    /// page layout changed.
    pub audio_elements: usize,
    /// Every heading path seen, in order (used to guess the ultimate).
    pub sections: Vec<Vec<String>>,
}

struct Hit {
    audio: NodeId,
    url: Url,
    file_page: Option<String>,
    section: Vec<String>,
}

/// Piece of a container's content, in order.
enum Piece {
    Text(String),
    Audio(NodeId),
}

struct Extractor<'a> {
    dom: &'a Dom,
    base: &'a Url,
    /// Heading anchor → heading text from the API's `sections` list.
    anchors: HashMap<&'a str, &'a str>,
}

impl Extractor<'_> {
    fn is_container(&self, n: NodeId) -> bool {
        self.dom.name(n).is_some_and(|name| CONTAINERS.contains(&name))
    }

    fn contains_audio(&self, n: NodeId) -> bool {
        self.dom.find(n, |d| self.dom.is(d, "audio")).is_some()
    }

    fn skipped(&self, n: NodeId) -> bool {
        self.dom.name(n).is_some_and(|name| SKIP_ELEMENTS.contains(&name)) || SKIP_CLASSES.iter().any(|c| self.dom.has_class(n, c))
    }

    /// `(level, text)` of a section heading; `None` for the table-of-contents heading and empty ones.
    fn heading(&self, n: NodeId) -> Option<(u8, String)> {
        let name = self.dom.name(n)?;
        let level = match name.as_bytes() {
            [b'h', d @ b'1'..=b'6'] => d - b'0',
            _ => return None,
        };
        let headline = self.dom.find(n, |d| self.dom.has_class(d, "mw-headline"));
        let anchor = headline.and_then(|h| self.dom.attr(h, "id")).or_else(|| self.dom.attr(n, "id"));
        if anchor == Some("mw-toc-heading") || self.dom.ancestor(n, |a| self.dom.attr(a, "id") == Some("toc") || self.dom.has_class(a, "toc")).is_some() {
            return None;
        }
        let from_api = anchor.and_then(|a| self.anchors.get(a)).map(|t| t.to_string()).filter(|t| !t.is_empty());
        let text = from_api.unwrap_or_else(|| self.dom.text(headline.unwrap_or(n), |d| self.skipped(d)));
        (!text.is_empty()).then_some((level, text))
    }

    fn audio_url(&self, audio: NodeId) -> Option<String> {
        let own = self.dom.attr(audio, "data-src").or_else(|| self.dom.attr(audio, "src")).filter(|u| !u.trim().is_empty());
        let from_source = || {
            let source = self.dom.find(audio, |d| self.dom.is(d, "source"))?;
            self.dom.attr(source, "src").or_else(|| self.dom.attr(source, "data-src"))
        };
        own.or_else(from_source).map(str::to_string)
    }

    fn file_page(&self, audio: NodeId) -> Option<String> {
        let link = self.dom.find(audio, |d| self.dom.is(d, "a") && self.dom.attr(d, "href").is_some_and(|h| h.contains("File:")))?;
        let url = canonical_url(self.dom.attr(link, "href")?, self.base)?;
        Some(url.to_string())
    }

    /// The container's content as text pieces and audio markers. Nested lists/tables (notes,
    /// translations) and nested containers with their own audio are left out.
    fn pieces(&self, container: NodeId) -> Vec<Piece> {
        let mut out = Vec::new();
        let mut todo: Vec<NodeId> = self.dom.children(container).iter().rev().copied().collect();
        while let Some(n) = todo.pop() {
            match &self.dom.nodes[n].kind {
                Kind::Text(t) => out.push(Piece::Text(t.clone())),
                Kind::Element { name, .. } => {
                    if name == "audio" || name == "video" {
                        out.push(Piece::Audio(n));
                        continue;
                    }
                    if self.skipped(n) || (self.is_container(n) && self.contains_audio(n)) {
                        continue;
                    }
                    if name == "br" {
                        out.push(Piece::Text(" ".into()));
                    }
                    todo.extend(self.dom.children(n).iter().rev());
                }
            }
        }
        out
    }

    /// Transcript per audio element of `container`. Buttons next to each other share the text
    /// after them (takes); a button followed by its own text gets that text.
    fn transcripts(&self, container: NodeId) -> HashMap<NodeId, Option<String>> {
        let decode = |s: &str| crate::html::decode_entities(s);
        let mut leading = String::new();
        let mut groups: Vec<(Vec<NodeId>, String)> = Vec::new();
        for piece in self.pieces(container) {
            match piece {
                Piece::Audio(a) => match groups.last_mut() {
                    Some((audios, text)) if text.trim().is_empty() => audios.push(a),
                    _ => groups.push((vec![a], String::new())),
                },
                Piece::Text(t) => match groups.last_mut() {
                    Some((_, text)) => text.push_str(&decode(&t)),
                    None => leading.push_str(&decode(&t)),
                },
            }
        }
        let mut out = HashMap::new();
        for (i, (audios, text)) in groups.into_iter().enumerate() {
            let text = if i == 0 { format!("{leading} {text}") } else { text };
            let transcript = clean_transcript(&text);
            for a in audios {
                out.insert(a, transcript.clone());
            }
        }
        out
    }
}

/// Extract the voice lines of a quotes page. `sections` are the API's (anchor, heading text)
/// pairs; `base` resolves relative links; `audio_prefix` is the allowed audio URL prefix;
/// `ultimate` is the agent's ultimate ability name, when known. Line types use the ultimate or,
/// failing that, [`guess_ultimate`].
pub(crate) fn extract_lines(html: &str, sections: &[(String, String)], base: &Url, audio_prefix: &str, ultimate: Option<&str>) -> Extracted {
    let dom = Dom::parse(html);
    let ex = Extractor {
        dom: &dom,
        base,
        anchors: sections.iter().map(|(a, t)| (a.as_str(), t.as_str())).collect(),
    };
    let mut out = Extracted::default();
    let mut path: Vec<(u8, String)> = Vec::new();
    // (container, hits) in document order.
    let mut groups: Vec<(NodeId, Vec<Hit>)> = Vec::new();
    let mut group_of: HashMap<NodeId, usize> = HashMap::new();
    let mut seen_urls: HashSet<String> = HashSet::new();

    let mut todo: Vec<NodeId> = dom.children(0).iter().rev().copied().collect();
    while let Some(n) = todo.pop() {
        if dom.name(n).is_none() || ex.dom.has_class(n, "mw-editsection") {
            continue;
        }
        if let Some((level, text)) = ex.heading(n) {
            while path.last().is_some_and(|(l, _)| *l >= level) {
                path.pop();
            }
            path.push((level, text));
            out.sections.push(path.iter().map(|(_, t)| t.clone()).collect());
            continue;
        }
        if dom.is(n, "audio") {
            out.audio_elements += 1;
            let Some(url) = ex.audio_url(n).and_then(|raw| canonical_url(&raw, base)) else { continue };
            if !is_allowed_audio(&url, audio_prefix) || !seen_urls.insert(url.to_string()) {
                continue;
            }
            let container = dom.ancestor(n, |a| ex.is_container(a)).or_else(|| dom.parent(n)).unwrap_or(0);
            let hit = Hit { audio: n, url, file_page: ex.file_page(n), section: path.iter().map(|(_, t)| t.clone()).collect() };
            let idx = *group_of.entry(container).or_insert_with(|| {
                groups.push((container, Vec::new()));
                groups.len() - 1
            });
            groups[idx].1.push(hit);
            continue;
        }
        todo.extend(dom.children(n).iter().rev());
    }

    let guessed = guess_ultimate(&out.sections);
    let ultimate = ultimate.filter(|u| !u.trim().is_empty()).map(str::to_string).or(guessed);
    let mut ids: HashSet<String> = HashSet::new();
    for (container, hits) in groups {
        let transcripts = ex.transcripts(container);
        // Takes: hits sharing one transcript within the container.
        let mut take_counts: HashMap<Option<String>, u32> = HashMap::new();
        for h in &hits {
            *take_counts.entry(transcripts.get(&h.audio).cloned().flatten()).or_default() += 1;
        }
        let mut take_no: HashMap<Option<String>, u32> = HashMap::new();
        for h in hits {
            let transcript = transcripts.get(&h.audio).cloned().flatten();
            let takes = take_counts.get(&transcript).copied().unwrap_or(1);
            let take = (takes > 1).then(|| {
                let n = take_no.entry(transcript.clone()).or_default();
                *n += 1;
                *n
            });
            let file = audio_file_name(&h.url).unwrap_or_else(|| "voice-line".into());
            let mut id = file.clone();
            let mut k = 2;
            while !ids.insert(id.clone()) {
                id = format!("{file}~{k}");
                k += 1;
            }
            let base_name = match &transcript {
                Some(t) => t.clone(),
                None => {
                    let file_title = title_from_file_name(&file).map(|t| split_camel(&t)).unwrap_or_else(|| file.clone());
                    match h.section.last() {
                        Some(s) => format!("{s} – {file_title}"),
                        None => file_title,
                    }
                }
            };
            let name = match take {
                Some(n) => format!("{base_name} (take {n})"),
                None => base_name,
            };
            out.lines.push(VoiceLine {
                id,
                name,
                transcript,
                line_type: line_type(&h.section, ultimate.as_deref()).map(str::to_string),
                section: h.section,
                audio_url: h.url.to_string(),
                file_page_url: h.file_page,
                take,
                clip_id: None,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &str = "https://static.wikia.nocookie.net/valorant/";

    fn base() -> Url {
        Url::parse("https://valorant.fandom.com/wiki/Test/Quotes").unwrap_or_else(|e| panic!("{e}"))
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn button(file: &str) -> String {
        format!(
            r#"<span><span class="audio-button"><span typeof="mw:File"><audio data-src="{PREFIX}images/a/ab/{file}/revision/latest?cb=1" controls=""><a href="https://valorant.fandom.com/wiki/File:{file}">https://valorant.fandom.com/wiki/File:{file}</a></audio></span></span><sup><a href="/wiki/File:{file}">&#160;&#160;</a></sup></span>"#
        )
    }

    #[test]
    fn line_type_table() {
        let ult = Some("Gale Force");
        let cases: &[(&[&str], Option<&str>)] = &[
            (&["Agent Selected"], Some("select-lock-in")),
            (&["Agent Selected/Unlocked"], Some("select-lock-in")),
            (&["Abilities", "Gust", "Cast"], Some("ability-callout")),
            (&["Abilities", "Gale Force", "Ally Cast"], Some("ultimate")),
            (&["Abilities", "Gale Force", "Enemy Cast"], Some("ultimate-enemy")),
            (&["Abilities", "Gale Force", "Kill"], Some("ultimate")),
            (&["Abilities", "Gust", "Kill"], Some("ability-callout")),
            (&["Buy Phase", "Match Start", "Attacking"], Some("match-end")),
            (&["Buy Phase", "Round Start", "Last round won", "While in the lead"], Some("round-start")),
            (&["Buy Phase", "Shop", "Let's Buy…"], Some("round-start")),
            (&["Buy Phase", "Match Point"], Some("round-start")),
            (&["Spike", "Planted"], Some("spike")),
            (&["Pings", "Ping spike"], Some("spike")),
            (&["Kill", "Headshot"], Some("kill")),
            (&["Kill", "One kill remaining"], Some("kill")),
            (&["Round End", "Ace"], Some("ace-clutch")),
            (&["Round End", "Flawless or Team Ace"], Some("ace-clutch")),
            (&["Round End", "Last Kill", "Enemy MVP"], Some("kill")),
            (&["Round End", "Low HP"], None),
            (&["Match End", "Match Win", "Icebox"], Some("match-end")),
            (&["Match End", "Runner-up"], Some("match-end")),
            (&["Agent-specific interactions"], Some("agent-interaction")),
            (&["Radio Commands", "Need healing"], None),
            (&["Other lines"], None),
            (&["Unused lines", "Match MVP"], Some("match-end")),
            (&[], None),
        ];
        for (section, expected) in cases {
            assert_eq!(line_type(&s(section), ult), *expected, "{section:?}");
        }
        // Without a known ultimate everything under Abilities is a callout, unless it says "Ultimate".
        assert_eq!(line_type(&s(&["Abilities", "Gale Force", "Enemy Cast"]), None), Some("ability-callout"));
        assert_eq!(line_type(&s(&["Abilities", "Gale Force (Ultimate)", "Enemy Cast"]), None), Some("ultimate-enemy"));
        // Killjoy is not a kill.
        assert_eq!(line_type(&s(&["Killjoy"]), None), None);
        // Ultimates with punctuation.
        assert_eq!(line_type(&s(&["Abilities", "NULL/cmd", "Ally Cast"]), Some("NULL/cmd")), Some("ultimate"));
    }

    #[test]
    fn ultimate_is_guessed_from_enemy_subsections() {
        let sections = vec![s(&["Abilities"]), s(&["Abilities", "Gust", "Cast"]), s(&["Abilities", "Gale Force", "Enemy Cast"]), s(&["Kill"])];
        assert_eq!(guess_ultimate(&sections).as_deref(), Some("Gale Force"));
        assert_eq!(guess_ultimate(&[s(&["Abilities", "Gust", "Cast"])]), None);
    }

    #[test]
    fn allowlist_and_canonical_urls() {
        let b = base();
        let ok = canonical_url(&format!("{PREFIX}images/a/ab/X.mp3/revision/latest?cb=123#t"), &b).unwrap_or_else(|| panic!());
        assert_eq!(ok.as_str(), format!("{PREFIX}images/a/ab/X.mp3/revision/latest"));
        assert!(is_allowed_audio(&ok, PREFIX));
        assert_eq!(audio_file_name(&ok).as_deref(), Some("X.mp3"));
        for bad in [
            "https://static.wikia.nocookie.net/othergame/images/a/ab/X.mp3/revision/latest",
            "https://static.wikia.nocookie.net.evil.example/valorant/images/X.mp3",
            "http://static.wikia.nocookie.net/valorant/images/X.mp3",
            "https://static.wikia.nocookie.net/valorant/../evil/X.mp3",
            "https://static.wikia.nocookie.net/valorant/images/a/ab/X.png/revision/latest",
            "https://evil.example/static.wikia.nocookie.net/valorant/X.mp3",
        ] {
            let url = canonical_url(bad, &b).unwrap_or_else(|| panic!("{bad}"));
            assert!(!is_allowed_audio(&url, PREFIX), "{bad}");
        }
        assert!(canonical_url("javascript:alert(1)", &b).is_none());
        assert!(canonical_url("data:audio/mp3;base64,AAAA", &b).is_none());
        let url = canonical_url(&format!("{PREFIX}X.mp3"), &b).unwrap_or_else(|| panic!());
        assert!(!is_allowed_audio(&url, ""));
        assert!(!is_allowed_audio(&url, "https://static.wikia.nocookie.net/valorant"));
    }

    #[test]
    fn quotes_and_transcript_cleanup() {
        assert_eq!(clean_transcript(r#"  "Watch this!" "#).as_deref(), Some("Watch this!"));
        assert_eq!(clean_transcript("“Curly.”").as_deref(), Some("Curly."));
        assert_eq!(clean_transcript(r#""One." *laughs* "Two.""#).as_deref(), Some(r#""One." *laughs* "Two.""#));
        assert_eq!(clean_transcript(r#"""#).as_deref(), Some("\""));
        assert_eq!(clean_transcript(" \u{a0} ").as_deref(), None);
        assert_eq!(clean_transcript("– \"Dash first\"").as_deref(), Some("Dash first"));
        assert_eq!(clean_transcript("\"Cut off—\"").as_deref(), Some("Cut off—"));
    }

    #[test]
    fn camel_case_file_titles() {
        assert_eq!(split_camel("JettUpdraftCast1"), "Jett Updraft Cast 1");
        assert_eq!(split_camel("KAYOFragKill"), "KAYO Frag Kill");
        assert_eq!(split_camel("Breeze Hop 2"), "Breeze Hop 2");
        assert_eq!(split_camel("x"), "x");
        assert_eq!(split_camel(""), "");
    }

    #[test]
    fn takes_share_a_transcript_and_split_buttons_do_not() {
        let html = format!(
            "<h2><span class=\"mw-headline\" id=\"A\">A</span></h2><ul><li>{}{} <i>*sighs*</i></li><li>{} \"First.\"<br>{} \"Second.\"</li></ul>",
            button("T1.mp3"),
            button("T2.mp3"),
            button("S1.mp3"),
            button("S2.mp3")
        );
        let ex = extract_lines(&html, &[], &base(), PREFIX, None);
        let got: Vec<_> = ex.lines.iter().map(|l| (l.id.as_str(), l.name.as_str(), l.transcript.as_deref(), l.take)).collect();
        assert_eq!(
            got,
            vec![
                ("T1.mp3", "*sighs* (take 1)", Some("*sighs*"), Some(1)),
                ("T2.mp3", "*sighs* (take 2)", Some("*sighs*"), Some(2)),
                ("S1.mp3", "First.", Some("First."), None),
                ("S2.mp3", "Second.", Some("Second."), None),
            ]
        );
        assert_eq!(ex.lines[0].file_page_url.as_deref(), Some("https://valorant.fandom.com/wiki/File:T1.mp3"));
    }
}
