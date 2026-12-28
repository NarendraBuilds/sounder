//! Myinstants instant pages (`myinstants.com/<lang>/instant/<slug>/`): find the sound file and title.
//!
//! The page layout (verified 2026-12-28) exposes the MP3 in several places; they are tried in order:
//! 1. `<meta property="og:audio" content="https://www.myinstants.com/media/sounds/x.mp3">`
//! 2. `<script>var preloadAudioUrl='/media/sounds/x.mp3';</script>`
//! 3. `<button id="instant-page-button-element" data-url="/media/sounds/x.mp3" …>`
//! 4. `<a href="/media/sounds/x.mp3" download …>`
//! 5. the first `/media/sounds/*.<audio ext>` reference anywhere in the page.
//!
//! Only files on myinstants.com are accepted. Myinstants' newer JSON API is not used: its terms
//! require "Powered by Myinstants" branding and forbid building indexes from it.

use url::Url;

use crate::files::audio_extension;
use crate::html;

/// What an instant page links to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstantPage {
    /// Sound title (`VINE BOOM SOUND`).
    pub title: Option<String>,
    /// Absolute URL of the sound file on myinstants.com.
    pub sound_url: Option<Url>,
}

/// Parse an instant page fetched from `page_url`.
pub fn parse_instant_page(html_text: &str, page_url: &Url) -> InstantPage {
    InstantPage { title: page_title(html_text), sound_url: sound_url(html_text, page_url) }
}

fn page_title(doc: &str) -> Option<String> {
    if let Some(t) = html::element_text_by_id(doc, "h1", "instant-page-title") {
        return Some(t);
    }
    if let Some(t) = html::meta_content(doc, "og:title") {
        let t = strip_suffix_ci(&t, " - Sound Button").trim().to_string();
        if !t.is_empty() {
            return Some(t);
        }
    }
    let t = html::title(doc)?;
    let t = strip_suffix_ci(&t, " | Myinstants");
    let t = strip_suffix_ci(t, " - Instant Sound Effect Button").trim().to_string();
    (!t.is_empty()).then_some(t)
}

fn strip_suffix_ci<'a>(s: &'a str, suffix: &str) -> &'a str {
    let n = s.len().saturating_sub(suffix.len());
    match s.get(n..) {
        Some(tail) if s.len() >= suffix.len() && tail.eq_ignore_ascii_case(suffix) => &s[..n],
        _ => s,
    }
}

fn sound_url(doc: &str, page_url: &Url) -> Option<Url> {
    let mut candidates: Vec<String> = Vec::new();
    for key in ["og:audio", "og:audio:secure_url", "og:audio:url"] {
        candidates.extend(html::meta_content(doc, key));
    }
    candidates.extend(preload_audio_url(doc));
    for tag in html::start_tags(doc, "button") {
        if html::attr(tag, "id").as_deref() == Some("instant-page-button-element") {
            candidates.extend(html::attr(tag, "data-url"));
        }
    }
    for tag in html::start_tags(doc, "a") {
        let attrs = html::tag_attrs(tag);
        if attrs.iter().any(|(k, _)| k == "download") {
            candidates.extend(attrs.into_iter().find(|(k, _)| k == "href").map(|(_, v)| v));
        }
    }
    candidates.extend(first_media_sound(doc));
    candidates.into_iter().find_map(|c| accept(&c, page_url))
}

/// `var preloadAudioUrl = '…';`
fn preload_audio_url(doc: &str) -> Option<String> {
    let pos = doc.find("preloadAudioUrl")?;
    let rest = doc[pos + "preloadAudioUrl".len()..].trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let quote = rest.chars().next().filter(|c| *c == '\'' || *c == '"')?;
    let body = &rest[1..];
    let end = body.find(quote)?;
    Some(html::decode_entities(&body[..end]))
}

/// First `/media/sounds/<file>.<audio ext>` reference in the document.
fn first_media_sound(doc: &str) -> Option<String> {
    let mut from = 0;
    while let Some(rel) = doc.get(from..).and_then(|s| s.find("/media/sounds/")) {
        let start = from + rel;
        let tail = &doc[start..];
        let end = tail.find(|c: char| c == '"' || c == '\'' || c == '<' || c == '>' || c == ')' || c.is_whitespace()).unwrap_or(tail.len());
        let candidate = &tail[..end];
        let path = candidate.split(['?', '#']).next().unwrap_or("");
        let file = path.rsplit('/').next().unwrap_or("");
        if audio_extension(file).is_some() {
            return Some(candidate.to_string());
        }
        from = start + "/media/sounds/".len();
    }
    None
}

fn accept(candidate: &str, page_url: &Url) -> Option<Url> {
    let candidate = candidate.trim();
    if candidate.is_empty() {
        return None;
    }
    let url = page_url.join(candidate).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    let on_site = host == "myinstants.com" || host.ends_with(".myinstants.com");
    let file = url.path_segments()?.rfind(|s| !s.is_empty())?;
    (matches!(url.scheme(), "http" | "https") && on_site && audio_extension(file).is_some()).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Url {
        Url::parse("https://www.myinstants.com/en/instant/vine-boom-sound-70972/").unwrap()
    }

    #[test]
    fn rejects_off_site_and_non_audio_links() {
        let doc = r#"<meta property="og:audio" content="https://evil.example/x.mp3"><a href="/media/sounds/readme.txt" download>x</a>"#;
        assert_eq!(parse_instant_page(doc, &page()).sound_url, None);
    }

    #[test]
    fn title_suffixes_are_stripped() {
        let doc = "<title>BRUH - Instant Sound Effect Button | Myinstants</title>";
        assert_eq!(parse_instant_page(doc, &page()).title.as_deref(), Some("BRUH"));
        let doc = r#"<meta property="og:title" content="BRUH - Sound Button"/>"#;
        assert_eq!(parse_instant_page(doc, &page()).title.as_deref(), Some("BRUH"));
        assert_eq!(parse_instant_page("", &page()), InstantPage::default());
    }
}
