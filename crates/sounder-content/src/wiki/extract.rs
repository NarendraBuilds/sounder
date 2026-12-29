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
use crate::html::collapse_ws;

/// Elements that hold one line (button + transcript).
const CONTAINERS: &[&str] = &["li", "td", "th", "dd", "dt", "p", "blockquote"];
/// Never part of a transcript.
const SKIP_ELEMENTS: &[&str] = &["sup", "script", "style", "img", "source", "noscript", "ul", "ol", "dl", "table", "figure"];
/// After a line's own text, these hold a note (a translation, a remark), not more speech.
const NOTE_ELEMENTS: &[&str] = &["p", "small"];
/// Most subpages (`<Agent>/Quotes/<Form>`) a quotes page may point at.
const MAX_SUBPAGES: usize = 3;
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

/// `s` without its parenthesised parts (`"Globules (Wingman, Dizzy, Thrash)"` → `"Globules "`).
fn without_parentheticals(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0usize;
    for c in s.chars() {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// Does this heading (below the ultimate) say the enemy team *hears* the lines ("Enemy Cast",
/// "Enemy Recast", "Heard by enemies", KAY/O's "Enemy Downed"/"Enemy Rebooted" next to "Ally
/// Downed"/"Ally Rebooted")? Headings about a target ("Kill detained enemy", "Enemy Captured",
/// "First enemy enters line of sight") don't.
fn is_heard_by_enemy(w: &[String]) -> bool {
    let enemy = |s: &String| s == "enemy" || s == "enemies";
    match w {
        [first] => enemy(first),
        [first, second, ..] if enemy(first) => {
            matches!(second.as_str(), "cast" | "recast" | "hears" | "hear" | "team" | "downed" | "rebooted" | "reboot")
        }
        _ => has_phrase(w, "heard by enemy") || has_phrase(w, "heard by enemies") || has_phrase(w, "heard by the enemy"),
    }
}

/// The `lineType` facet value for a line under `section` (outermost heading first).
///
/// Under *Abilities*, lines of the agent's ultimate are `ultimate` (or `ultimate-enemy` below an
/// "Enemy Cast"-style heading, see [`is_heard_by_enemy`]) and every other ability is
/// `ability-callout`. A heading that only names the ultimate in parentheses ("Globules (Wingman,
/// Dizzy, Thrash)") isn't the ultimate's. Elsewhere the deepest heading that matches
/// [`SECTION_RULES`] wins (Kill → Headshot is `kill`; Radio Commands has none).
pub(crate) fn line_type(section: &[String], ultimate: Option<&str>) -> Option<&'static str> {
    let segments: Vec<Vec<String>> = section.iter().map(|s| words(s)).collect();
    let in_abilities = segments.first().is_some_and(|w| has_phrase(w, "abilities") || has_phrase(w, "ability"));
    if in_abilities {
        let ult = ultimate.map(words).filter(|w| !w.is_empty()).map(|w| w.join(" "));
        let names_ult = |raw: &String, w: &[String]| {
            has_phrase(w, "ultimate") || ult.as_deref().is_some_and(|u| has_phrase(&words(&without_parentheticals(raw)), u))
        };
        let ult_at = section.iter().zip(&segments).position(|(raw, w)| names_ult(raw, w));
        return Some(match ult_at {
            Some(at) if segments[at + 1..].iter().any(|w| is_heard_by_enemy(w)) => "ultimate-enemy",
            Some(_) => "ultimate",
            None => "ability-callout",
        });
    }
    segments.iter().rev().find_map(|w| SECTION_RULES.iter().find(|(_, phrases)| phrases.iter().any(|p| has_phrase(w, p))).map(|(t, _)| *t))
}

/// When the ultimate's name is unknown: the ability with an "Enemy Cast"-style subsection (only
/// ultimates have lines for the enemy team). The last such ability wins.
pub(crate) fn guess_ultimate(sections: &[Vec<String>]) -> Option<String> {
    sections
        .iter()
        .rev()
        .find(|s| s.len() >= 3 && has_phrase(&words(&s[0]), "abilities") && s[2..].iter().any(|h| is_heard_by_enemy(&words(h))))
        .map(|s| collapse_ws(&without_parentheticals(&s[1])))
        .filter(|s| !s.is_empty())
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

/// A note by the wiki's editors instead of speech (`(For the entire transcription amongst the
/// agents, see …)`, `(See …)`).
fn is_editor_note(s: &str) -> bool {
    let lower = s.to_lowercase();
    s.starts_with('(') && s.ends_with(')') && (lower.starts_with("(for ") || lower.starts_with("(see "))
}

fn clean_transcript(raw: &str) -> Option<String> {
    let text = collapse_ws(raw);
    let text = text.trim().trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '–' | '—' | '|' | ':'));
    // A trailing "†" marks lines unique to a form (Reyna's Empress, Veto's Evolution).
    let text = strip_outer_quotes(text.trim_end_matches(|c: char| c == '†' || c.is_whitespace()));
    (!text.is_empty() && !is_editor_note(text)).then(|| text.to_string())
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
    /// The ultimate's name the line types were derived from (given or guessed).
    pub ultimate: Option<String>,
    /// Titles of the page's own subpages it links to (`Reyna/Quotes/Empress`: lines of an
    /// ultimate form kept on their own page), in page order, at most [`MAX_SUBPAGES`].
    pub subpages: Vec<String>,
    /// The page was too large or too complex to read completely.
    pub truncated: bool,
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
    /// Per node: is there an `<audio>` below it? (Computed once, bottom-up.)
    audio_below: Vec<bool>,
}

impl Extractor<'_> {
    fn is_container(&self, n: NodeId) -> bool {
        self.dom.name(n).is_some_and(|name| CONTAINERS.contains(&name))
    }

    fn contains_audio(&self, n: NodeId) -> bool {
        self.audio_below.get(n).copied().unwrap_or(false)
    }

    fn is_heading_element(&self, n: NodeId) -> bool {
        self.dom.name(n).is_some_and(|name| matches!(name.as_bytes(), [b'h', b'1'..=b'6']))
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
    /// translations), paragraphs after the spoken text (notes) and nested containers with their
    /// own audio are left out.
    fn pieces(&self, container: NodeId) -> Vec<Piece> {
        let mut out = Vec::new();
        let mut seen_audio = false;
        // Some text followed an audio button: a later paragraph is a note, not speech.
        let mut spoken = false;
        let mut todo: Vec<NodeId> = self.dom.children(container).iter().rev().copied().collect();
        while let Some(n) = todo.pop() {
            match &self.dom.nodes[n].kind {
                Kind::Text(t) => {
                    spoken |= seen_audio && !crate::html::decode_entities(t).trim().is_empty();
                    out.push(Piece::Text(t.clone()));
                }
                Kind::Element { name, .. } => {
                    if name == "audio" || name == "video" {
                        seen_audio = true;
                        out.push(Piece::Audio(n));
                        continue;
                    }
                    if self.skipped(n) || (self.is_container(n) && self.contains_audio(n)) {
                        continue;
                    }
                    if spoken && NOTE_ELEMENTS.contains(&name.as_str()) && !self.contains_audio(n) {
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

/// A quotes page as the parse API returns it.
pub(crate) struct Page<'a> {
    /// The page title (`Jett/Quotes`): links to `<title>/…` are its subpages.
    pub title: &'a str,
    pub html: &'a str,
    /// The API's (anchor, heading text) pairs.
    pub sections: &'a [(String, String)],
    /// Resolves relative links.
    pub base: &'a Url,
}

/// Extract the voice lines of a quotes page. `audio_prefix` is the allowed audio URL prefix;
/// `ultimate` is the agent's ultimate ability name, when known. Line types use the ultimate or,
/// failing that, [`guess_ultimate`].
pub(crate) fn extract_lines(page: &Page<'_>, audio_prefix: &str, ultimate: Option<&str>) -> Extracted {
    let base = page.base;
    let dom = Dom::parse(page.html);
    // Node ids grow from parent to child, so one reverse pass sees every child before its parent.
    let mut audio_below = vec![false; dom.nodes.len()];
    for n in (1..dom.nodes.len()).rev() {
        if (audio_below[n] || dom.is(n, "audio"))
            && let Some(p) = dom.parent(n)
        {
            audio_below[p] = true;
        }
    }
    let ex = Extractor { dom: &dom, base, anchors: page.sections.iter().map(|(a, t)| (a.as_str(), t.as_str())).collect(), audio_below };
    let mut out = Extracted { truncated: dom.truncated, ..Extracted::default() };
    let subpage_prefix = format!("{}/", page.title);
    let mut path: Vec<(u8, String)> = Vec::new();
    // (container, hits) in document order.
    let mut groups: Vec<(NodeId, Vec<Hit>)> = Vec::new();
    let mut group_of: HashMap<NodeId, usize> = HashMap::new();
    let mut seen_urls: HashSet<String> = HashSet::new();

    // (node, nearest enclosing container).
    let mut todo: Vec<(NodeId, Option<NodeId>)> = dom.children(0).iter().rev().map(|&c| (c, None)).collect();
    while let Some((n, container)) = todo.pop() {
        if dom.name(n).is_none() || ex.dom.has_class(n, "mw-editsection") {
            continue;
        }
        // A heading holding an audio button is a line typed as a heading by mistake, not a section.
        let line_in_heading = ex.is_heading_element(n) && ex.contains_audio(n);
        if !line_in_heading && let Some((level, text)) = ex.heading(n) {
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
            let container = container.or_else(|| dom.parent(n)).unwrap_or(0);
            let hit = Hit { audio: n, url, file_page: ex.file_page(n), section: path.iter().map(|(_, t)| t.clone()).collect() };
            let idx = *group_of.entry(container).or_insert_with(|| {
                groups.push((container, Vec::new()));
                groups.len() - 1
            });
            groups[idx].1.push(hit);
            continue;
        }
        if dom.is(n, "a")
            && let Some(sub) = dom.attr(n, "title").map(str::trim).filter(|t| t.len() > subpage_prefix.len() && t.starts_with(&subpage_prefix))
            && out.subpages.len() < MAX_SUBPAGES
            && !out.subpages.iter().any(|s| s == sub)
        {
            out.subpages.push(sub.to_string());
        }
        let inner = if line_in_heading || ex.is_container(n) { Some(n) } else { container };
        todo.extend(dom.children(n).iter().rev().map(|&c| (c, inner)));
    }

    let guessed = guess_ultimate(&out.sections);
    let ultimate = ultimate.filter(|u| !u.trim().is_empty()).map(str::to_string).or(guessed);
    out.ultimate = ultimate.clone();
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
                speaker_id: None,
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

    fn extract(html: &str) -> Extracted {
        let base = base();
        extract_lines(&Page { title: "Test/Quotes", html, sections: &[], base: &base }, PREFIX, None)
    }

    fn headline(level: u8, text: &str) -> String {
        format!("<h{level}><span class=\"mw-headline\" id=\"{}\">{text}</span></h{level}>", text.replace(' ', "_"))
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
            // Headings below the ultimate about a target, not about who hears the line.
            (&["Abilities", "Gale Force", "Kill detained enemy"], Some("ultimate")),
            (&["Abilities", "Gale Force", "First enemy enters line of sight"], Some("ultimate")),
            (&["Abilities", "Gale Force", "Enemy Captured"], Some("ultimate")),
            (&["Abilities", "Gale Force", "Afflicted enemy"], Some("ultimate")),
            (&["Abilities", "Gale Force", "Enemy Recast"], Some("ultimate-enemy")),
            (&["Abilities", "Gale Force", "Heard by enemies"], Some("ultimate-enemy")),
            (&["Abilities", "Gale Force", "Enemy"], Some("ultimate-enemy")),
        // KAY/O's NULL/cmd: lines for allies and for enemies when downed or rebooted.
        (&["Abilities", "Gale Force", "Ally Downed"], Some("ultimate")),
        (&["Abilities", "Gale Force", "Enemy Downed"], Some("ultimate-enemy")),
        (&["Abilities", "Gale Force", "Ally Rebooted"], Some("ultimate")),
        (&["Abilities", "Gale Force", "Enemy Rebooted"], Some("ultimate-enemy")),
        (&["Abilities", "Gale Force", "Downed", "Enemy Downed"], Some("ultimate-enemy")),
            // Headings that only list the ultimate in parentheses.
            (&["Abilities", "Puffs (Gust, Gale Force)", "Picking up Gust"], Some("ability-callout")),
            (&["Abilities", "Energy (Hop, Gale Force)", "Depleted"], Some("ability-callout")),
            (&["Abilities", "Whispers (Gust and Gale Force)"], Some("ability-callout")),
            // Subpage lines ("Abilities (<form>)").
            (&["Abilities (Squall)", "Gale Force", "Enemy Cast"], Some("ultimate-enemy")),
            (&["Abilities (Gale Force)", "Gust", "Cast"], Some("ability-callout")),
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
        // A target heading is no hint; the parenthetical of a heading isn't part of the name.
        assert_eq!(guess_ultimate(&[s(&["Abilities", "Gust", "Kill detained enemy"])]), None);
        assert_eq!(guess_ultimate(&[s(&["Abilities", "Gale Force (Ultimate)", "Enemy Cast"])]).as_deref(), Some("Gale Force"));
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
        // "†" marks a line unique to a form; it isn't part of the line.
        assert_eq!(clean_transcript("\"Invented unique line.\"†").as_deref(), Some("Invented unique line."));
        assert_eq!(clean_transcript("\"Invented unique line.\" † ").as_deref(), Some("Invented unique line."));
        // Editor notes are no transcript; stage directions are.
        assert_eq!(clean_transcript("(For the full exchange, see Demo/Lore.)"), None);
        assert_eq!(clean_transcript("(see Demo/Lore)"), None);
        assert_eq!(clean_transcript("(sighs)").as_deref(), Some("(sighs)"));
    }

    #[test]
    fn notes_after_the_spoken_text_are_left_out() {
        let html = format!(
            "{}<table><tr><td>{} \"Invented line, friend!\"\n<p>(Demo: an invented translation)\n</p></td><td>{}<p>\"Invented line in a paragraph.\"</p></td></tr></table><ul><li>{} <small>(Invented editor remark)</small></li></ul>",
            headline(2, "Interactions"),
            button("N1.mp3"),
            button("N2.mp3"),
            button("N3.mp3"),
        );
        let ex = extract(&html);
        let got: Vec<_> = ex.lines.iter().map(|l| (l.id.as_str(), l.transcript.as_deref())).collect();
        assert_eq!(
            got,
            vec![
                ("N1.mp3", Some("Invented line, friend!")),
                ("N2.mp3", Some("Invented line in a paragraph.")),
                ("N3.mp3", Some("(Invented editor remark)")),
            ]
        );
    }

    #[test]
    fn editor_notes_fall_back_to_the_section_and_file_name() {
        let html = format!(
            "{}<ul><li>{} <i>(For the full exchange amongst the agents, see <a href=\"/wiki/Demo/Lore\">Demo/Lore</a>.)</i></li></ul>",
            headline(2, "Audio Logs"),
            button("DemoAudioLog1.mp3")
        );
        let ex = extract(&html);
        assert_eq!(ex.lines.len(), 1);
        assert_eq!(ex.lines[0].transcript, None);
        assert_eq!(ex.lines[0].name, "Audio Logs – Demo Audio Log 1");
    }

    #[test]
    fn audio_inside_a_heading_is_a_line_of_the_section_above() {
        let html = format!(
            "{}{}{}<ul><li>{} \"Invented enemy line.\"</li></ul><h4><span class=\"mw-headline\" id=\"x\">{} \"Invented line in a heading.\"</span></h4>{}<ul><li>{} \"Invented kill.\"</li></ul>",
            headline(2, "Abilities"),
            headline(3, "Gale Force"),
            headline(4, "Enemy Cast"),
            button("BreezeUltEnemy1.mp3"),
            button("BreezeUltEnemy2.mp3"),
            headline(2, "Kill"),
            button("BreezeKill.mp3"),
        );
        let ex = extract(&html);
        let got: Vec<_> = ex.lines.iter().map(|l| (l.id.as_str(), l.transcript.as_deref(), l.section.join(" > "), l.line_type.as_deref())).collect();
        assert_eq!(
            got,
            vec![
                ("BreezeUltEnemy1.mp3", Some("Invented enemy line."), "Abilities > Gale Force > Enemy Cast".to_string(), Some("ultimate-enemy")),
                ("BreezeUltEnemy2.mp3", Some("Invented line in a heading."), "Abilities > Gale Force > Enemy Cast".to_string(), Some("ultimate-enemy")),
                ("BreezeKill.mp3", Some("Invented kill."), "Kill".to_string(), Some("kill")),
            ]
        );
        assert_eq!(ex.ultimate.as_deref(), Some("Gale Force"));
        assert_eq!(ex.sections.len(), 4);
    }

    /// KAY/O's page: NULL/cmd has lines for allies and for enemies when he's downed or rebooted.
    #[test]
    fn ultimate_lines_heard_by_enemies_when_downed_or_rebooted() {
        let html = format!(
            "{}{}{}<ul><li>{} \"Invented ally downed.\"</li></ul>{}<ul><li>{} \"Invented enemy downed.\"</li></ul>{}<ul><li>{} \"Invented ally rebooted.\"</li></ul>{}<ul><li>{} \"Invented enemy rebooted.\"</li></ul>",
            headline(2, "Abilities"),
            headline(3, "NULL/cmd"),
            headline(4, "Ally Downed"),
            button("KAYOUltDowned1.mp3"),
            headline(4, "Enemy Downed"),
            button("KAYOUltDowned2.mp3"),
            headline(4, "Ally Rebooted"),
            button("KAYOUltReboot1.mp3"),
            headline(4, "Enemy Rebooted"),
            button("KAYOUltReboot3.mp3"),
        );
        let base = base();
        let ex = extract_lines(&Page { title: "KAYO/Quotes", html: &html, sections: &[], base: &base }, PREFIX, Some("NULL/cmd"));
        let got: Vec<_> = ex.lines.iter().map(|l| (l.id.as_str(), l.line_type.as_deref())).collect();
        assert_eq!(
            got,
            vec![
                ("KAYOUltDowned1.mp3", Some("ultimate")),
                ("KAYOUltDowned2.mp3", Some("ultimate-enemy")),
                ("KAYOUltReboot1.mp3", Some("ultimate")),
                ("KAYOUltReboot3.mp3", Some("ultimate-enemy")),
            ]
        );
        // Without the ultimate's name, these headings point at it too.
        let guessed = extract_lines(&Page { title: "KAYO/Quotes", html: &html, sections: &[], base: &base }, PREFIX, None);
        assert_eq!(guessed.ultimate.as_deref(), Some("NULL/cmd"));
    }

    #[test]
    fn collects_links_to_the_pages_own_subpages() {
        let html = concat!(
            "<p>Main article: <a href=\"/wiki/Test/Quotes/Storm#Storm\" title=\"Test/Quotes/Storm\">Test/Quotes/Storm</a></p>",
            "<a href=\"/wiki/Other/Quotes/Storm\" title=\"Other/Quotes/Storm\">another agent's</a>",
            "<a title=\"Test/Quotes/Storm\">again</a><a title=\"Test/Quotes/\">empty</a><a title=\"Test/Quotes\">itself</a>",
            "<a title=\"Test/Quotes/Calm\">1</a><a title=\"Test/Quotes/Breeze\">2</a><a title=\"Test/Quotes/Gust\">3</a>",
        );
        let ex = extract(html);
        assert_eq!(ex.subpages, vec!["Test/Quotes/Storm", "Test/Quotes/Calm", "Test/Quotes/Breeze"]);
        assert!(ex.lines.is_empty());
        assert!(!ex.truncated);
    }

    #[test]
    fn oversized_pages_are_reported_as_truncated() {
        let html = format!("{}<ul><li>{} \"Invented.\"</li></ul>{}", headline(2, "Kill"), button("K.mp3"), "<i>".repeat(super::super::dom::MAX_NODES));
        let ex = extract(&html);
        assert!(ex.truncated);
        assert_eq!(ex.lines.len(), 1);
    }

    /// Broken or vandalised markup (unclosed or deeply nested elements, stray end tags, many
    /// audio buttons in one huge container) stays fast.
    fn hostile_pages(scale: usize) -> Vec<String> {
        let audio = |i: usize| format!("<audio data-src=\"{PREFIX}images/a/ab/H{i}.mp3\"></audio>");
        vec![
            "<b>".repeat(6 * scale) + &"</i>".repeat(6 * scale),
            "<span>".repeat(2 * scale) + &(0..scale / 3).map(|i| format!("<li>{}x", audio(i))).collect::<String>(),
            "<span>".repeat(3 * scale / 2) + &(0..scale / 5).map(|i| format!("{} y ", audio(i))).collect::<String>(),
            "<blockquote>".repeat(scale / 5) + &audio(0) + " z",
            format!("<ul><li>{}</li></ul>", (0..scale / 5).map(audio).collect::<String>()),
            "<h2>".repeat(scale) + &audio(0),
        ]
    }

    #[test]
    fn hostile_pages_stay_fast() {
        let started = std::time::Instant::now();
        for html in hostile_pages(20_000) {
            let ex = extract(&html);
            assert!(ex.lines.len() <= ex.audio_elements);
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(15), "{:?}", started.elapsed());
    }

    /// The reviewer's payload sizes (about 4 MB each): `cargo test --release -p sounder-content
    /// hostile_pages_at_full_size -- --ignored --nocapture`.
    #[test]
    #[ignore = "slow in debug builds"]
    fn hostile_pages_at_full_size() {
        for (i, html) in hostile_pages(100_000).into_iter().enumerate() {
            let started = std::time::Instant::now();
            let ex = extract(&html);
            eprintln!("payload {i}: {} KB, {} lines, {:?}", html.len() / 1024, ex.lines.len(), started.elapsed());
            assert!(started.elapsed() < std::time::Duration::from_secs(5));
        }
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
        let ex = extract(&html);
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
