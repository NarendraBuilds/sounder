//! Valorant voice lines from the Valorant Wiki (Fandom), source `valorant-wiki`.
//!
//! Each agent has a `<Agent>/Quotes` page listing its lines with an audio player per line. Sounder
//! reads the page through the MediaWiki parse API
//! (`api.php?action=parse&page=Jett/Quotes&prop=text|sections&format=json&formatversion=2`), which
//! answers with the rendered HTML; the article pages themselves answer bots with HTTP 403.
//!
//! * Lines are extracted in page order (see [`extract`]); only `<audio>` URLs under
//!   [`Endpoints::valorant_wiki_audio`](crate::Endpoints) (`https://static.wikia.nocookie.net/valorant/`)
//!   are kept, each once.
//! * Parsed pages are cached in memory for 30 minutes (8 pages at most).
//! * Callers pass line *ids*; audio is only downloaded from URLs this module extracted, never from
//!   a URL supplied by the UI.
//! * The registry kill-switch (`enabled: false`) blocks listing, previews and downloads.
//!
//! The audio is © Riot Games: personal use, downloaded from the wiki's CDN to the user's PC,
//! never hosted by Sounder.

pub(crate) mod dom;
pub(crate) mod extract;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use sounder_model::{AgentVoiceLines, Facet, IntegrationMode, SourceInfo, ValorantAgent, VoiceLine};
use url::Url;

use crate::files::{looks_like_text_document, sanitize_stem, sniff_audio};
use crate::html::{collapse_ws, decode_entities, strip_tags};
use crate::rights::rights_notice;
use crate::{ContentError, ContentService, DownloadedAudio, Result, http};

/// Registry id of the Valorant Wiki (`data/sources.yaml`).
pub const SOURCE_ID: &str = "valorant-wiki";
/// Largest voice-line file Sounder downloads (real lines are 20–300 KB).
pub const MAX_VOICE_LINE_BYTES: u64 = 8 * 1024 * 1024;

const PAGE_MAX_BYTES: u64 = 8 * 1024 * 1024;
const PAGE_TIMEOUT: Duration = Duration::from_secs(30);
const AUDIO_TIMEOUT: Duration = Duration::from_secs(30);
const CACHE_TTL: Duration = Duration::from_secs(30 * 60);
const CACHE_MAX_PAGES: usize = 8;
const ROLES: &[&str] = &["duelist", "initiator", "controller", "sentinel"];

/// Wiki page titles that differ from the agent's display name.
const TITLE_OVERRIDES: &[(&str, &str)] = &[("kay-o", "KAYO")];

/// The wiki title of an agent (`kay-o`/"KAY/O" → `KAYO`, `jett`/"Jett" → `Jett`): the override
/// table, else the display name without characters MediaWiki titles can't use.
pub fn wiki_agent_title(agent_id: &str, agent_name: &str) -> Option<String> {
    if let Some((_, title)) = TITLE_OVERRIDES.iter().find(|(id, _)| *id == agent_id) {
        return Some((*title).to_string());
    }
    let kept: String = agent_name.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '\'' | '-' | '.')).collect();
    let title = collapse_ws(&kept);
    (!title.is_empty()).then_some(title)
}

/// `url` without query and fragment: the key that identifies a wiki audio file
/// (`…/X.mp3/revision/latest?cb=1` and `…/X.mp3/revision/latest` are the same line). Other strings
/// are returned trimmed.
pub fn voice_line_key(url: &str) -> String {
    match Url::parse(url.trim()) {
        Ok(mut u) => {
            u.set_query(None);
            u.set_fragment(None);
            u.to_string()
        }
        Err(_) => url.trim().to_string(),
    }
}

/// Tags for an imported line: `category: valorant`, the agent, its role, the line type and
/// `language: en` (the quotes pages are the English voice-over).
pub fn voice_line_tags(agent: &ValorantAgent, line: &VoiceLine) -> BTreeMap<Facet, Vec<String>> {
    let mut tags = BTreeMap::new();
    tags.insert(Facet::Category, vec!["valorant".to_string()]);
    tags.insert(Facet::Agent, vec![agent.id.clone()]);
    if ROLES.contains(&agent.role.as_str()) {
        tags.insert(Facet::Role, vec![agent.role.clone()]);
    }
    if let Some(t) = &line.line_type {
        tags.insert(Facet::LineType, vec![t.clone()]);
    }
    tags.insert(Facet::Language, vec!["en".to_string()]);
    tags
}

/// Credits line stored with an imported clip.
pub fn voice_line_attribution(agent_name: &str, line: &VoiceLine, page_url: &str) -> String {
    let link = line.file_page_url.as_deref().unwrap_or(page_url);
    format!("{agent_name} voice line. VALORANT © Riot Games. From the Valorant Wiki ({link}); personal use only.")
}

fn ultimate_name(agent: &ValorantAgent) -> Option<&str> {
    agent.abilities.iter().find(|a| a.slot.eq_ignore_ascii_case("ultimate")).map(|a| a.name.as_str())
}

/// A parsed `action=parse` response.
#[derive(Debug)]
pub(crate) struct ApiPage {
    pub html: String,
    /// (anchor, heading text)
    pub sections: Vec<(String, String)>,
}

/// Parse the API's JSON. `Ok(None)` when the page doesn't exist (no quotes page for the agent yet).
pub(crate) fn parse_api_response(text: &str) -> Result<Option<ApiPage>> {
    let v: Value =
        serde_json::from_str(text).map_err(|e| ContentError::Parse(format!("the wiki API sent something unexpected ({e})")))?;
    if let Some(err) = v.get("error") {
        let code = err.get("code").and_then(Value::as_str).unwrap_or("");
        if matches!(code, "missingtitle" | "pagecannotexist") {
            return Ok(None);
        }
        let info = err.get("info").and_then(Value::as_str).unwrap_or("no details");
        return Err(ContentError::Parse(format!("the wiki API refused the request ({code}: {info})")));
    }
    let parse = v.get("parse").ok_or_else(|| ContentError::Parse("the wiki API response has no page".into()))?;
    let html = match parse.get("text") {
        Some(Value::String(s)) => s.clone(),
        Some(obj) => obj.get("*").and_then(Value::as_str).unwrap_or_default().to_string(),
        None => return Err(ContentError::Parse("the wiki API response has no page text".into())),
    };
    let sections = parse
        .get("sections")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|s| {
                    let anchor = s.get("anchor").and_then(Value::as_str)?;
                    let line = s.get("line").and_then(Value::as_str)?;
                    Some((anchor.to_string(), collapse_ws(&decode_entities(&strip_tags(line)))))
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Some(ApiPage { html, sections }))
}

/// In-memory cache of parsed pages, keyed by agent id.
#[derive(Default)]
pub(crate) struct WikiCache {
    pages: Mutex<HashMap<String, (Instant, Arc<AgentVoiceLines>)>>,
}

impl WikiCache {
    fn get(&self, agent_id: &str) -> Option<Arc<AgentVoiceLines>> {
        let pages = self.pages.lock().unwrap_or_else(|e| e.into_inner());
        pages.get(agent_id).filter(|(at, _)| at.elapsed() < CACHE_TTL).map(|(_, p)| p.clone())
    }

    fn put(&self, agent_id: &str, page: Arc<AgentVoiceLines>) {
        let mut pages = self.pages.lock().unwrap_or_else(|e| e.into_inner());
        pages.retain(|_, (at, _)| at.elapsed() < CACHE_TTL);
        while pages.len() >= CACHE_MAX_PAGES {
            let Some(oldest) = pages.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone()) else { break };
            pages.remove(&oldest);
        }
        pages.insert(agent_id.to_string(), (Instant::now(), page));
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.pages.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

impl ContentService {
    /// The registry entry, or why the wiki can't be used (kill-switch, reference-only).
    fn wiki_source(&self) -> Result<SourceInfo> {
        let source = self.source(SOURCE_ID).ok_or_else(|| ContentError::SourceDisabled("Valorant Wiki".into()))?;
        if !source.enabled {
            return Err(ContentError::SourceDisabled(source.name));
        }
        if matches!(source.mode, IntegrationMode::Reference | IntegrationMode::Unsupported) {
            return Err(ContentError::Unsupported(format!("{} is listed for reference only; Sounder doesn't import from it.", source.name)));
        }
        Ok(source)
    }

    fn wiki_api(&self) -> Result<Url> {
        Url::parse(self.endpoints.valorant_wiki_api.trim()).map_err(|e| ContentError::Parse(format!("Valorant Wiki API URL: {e}")))
    }

    /// The allowed audio prefix, normalized (absolute, ending in `/`).
    fn wiki_audio_prefix(&self) -> String {
        match Url::parse(self.endpoints.valorant_wiki_audio.trim()) {
            Ok(u) if u.as_str().ends_with('/') => u.to_string(),
            Ok(u) => format!("{u}/"),
            Err(_) => String::new(),
        }
    }

    async fn fetch_wiki_lines(&self, agent: &ValorantAgent, title: &str, source: &SourceInfo) -> Result<AgentVoiceLines> {
        let page_title = format!("{title}/Quotes");
        let mut api = self.wiki_api()?;
        let page_url = api.join(&format!("/wiki/{}", page_title.replace(' ', "_"))).map_err(|e| ContentError::Parse(e.to_string()))?;
        api.query_pairs_mut()
            .append_pair("action", "parse")
            .append_pair("page", &page_title)
            .append_pair("prop", "text|sections")
            .append_pair("format", "json")
            .append_pair("formatversion", "2")
            .append_pair("redirects", "1")
            .append_pair("disableeditsection", "1")
            .append_pair("disabletoc", "1")
            .append_pair("disablelimitreport", "1");
        let text = http::get_text(&self.client, api.as_str(), PAGE_MAX_BYTES, PAGE_TIMEOUT, &[("Accept", "application/json")]).await?;
        let lines = match parse_api_response(&text)? {
            None => Vec::new(),
            Some(page) => {
                let prefix = self.wiki_audio_prefix();
                let ex = extract::extract_lines(&page.html, &page.sections, &page_url, &prefix, ultimate_name(agent));
                if ex.lines.is_empty() && ex.audio_elements > 0 {
                    return Err(ContentError::Parse(format!(
                        "the {page_title} page has {} audio players but none Sounder can read",
                        ex.audio_elements
                    )));
                }
                ex.lines
            }
        };
        Ok(AgentVoiceLines {
            agent_id: agent.id.clone(),
            agent_name: agent.name.clone(),
            page_url: page_url.to_string(),
            lines,
            rights_notice: rights_notice(source),
        })
    }

    async fn wiki_page(&self, agent: &ValorantAgent, refresh: bool) -> Result<(SourceInfo, Arc<AgentVoiceLines>)> {
        let source = self.wiki_source()?;
        let title = wiki_agent_title(&agent.id, &agent.name)
            .ok_or_else(|| ContentError::Unsupported(format!("no wiki page is known for agent {:?}", agent.id)))?;
        if !refresh && let Some(page) = self.wiki_cache.get(&agent.id) {
            return Ok((source, page));
        }
        let page = Arc::new(self.fetch_wiki_lines(agent, &title, &source).await?);
        self.wiki_cache.put(&agent.id, page.clone());
        Ok((source, page))
    }

    /// One line of the (cached) page plus the validated audio URL.
    async fn wiki_line(&self, agent: &ValorantAgent, line_id: &str) -> Result<(SourceInfo, Arc<AgentVoiceLines>, VoiceLine, Url)> {
        let (source, page) = self.wiki_page(agent, false).await?;
        let line = page
            .lines
            .iter()
            .find(|l| l.id == line_id)
            .cloned()
            .ok_or_else(|| ContentError::Unsupported(format!("{line_id} is no longer on {}'s quotes page", agent.name)))?;
        let url = Url::parse(&line.audio_url).ok().filter(|u| extract::is_allowed_audio(u, &self.wiki_audio_prefix()));
        let url = url.ok_or_else(|| ContentError::Unsupported("this voice line isn't hosted on the Valorant Wiki".into()))?;
        Ok((source, page, line, url))
    }

    pub(crate) async fn agent_voice_lines_impl(&self, agent: &ValorantAgent, refresh: bool) -> Result<AgentVoiceLines> {
        let (_, page) = self.wiki_page(agent, refresh).await?;
        Ok((*page).clone())
    }

    pub(crate) async fn voice_line_audio_impl(&self, agent: &ValorantAgent, line_id: &str) -> Result<Vec<u8>> {
        let (_, _, _, url) = self.wiki_line(agent, line_id).await?;
        let mut resp = http::send(self.client.get(url), AUDIO_TIMEOUT).await?;
        if !resp.status().is_success() {
            return Err(http::status_error(&resp));
        }
        let mime = http::content_type(&resp);
        if mime.as_deref().is_some_and(http::is_document_mime) {
            return Err(ContentError::Unsupported("the wiki sent a web page instead of audio".into()));
        }
        let body = http::read_capped(&mut resp, MAX_VOICE_LINE_BYTES).await?;
        let audio_mime = mime.as_deref().is_some_and(http::is_audio_mime);
        if body.is_empty() || looks_like_text_document(&body) || (!audio_mime && sniff_audio(&body).is_none()) {
            return Err(ContentError::Unsupported("the wiki sent something that isn't audio".into()));
        }
        Ok(body)
    }

    pub(crate) async fn download_voice_line_impl(&self, agent: &ValorantAgent, line_id: &str, dest_dir: &Path) -> Result<(VoiceLine, DownloadedAudio)> {
        let (source, page, line, url) = self.wiki_line(agent, line_id).await?;
        let file = extract::audio_file_name(&url).unwrap_or_else(|| line.id.clone());
        let stem = sanitize_stem(file.rsplit_once('.').map_or(file.as_str(), |(s, _)| s));
        let path = http::download_audio(&self.client, &url, dest_dir, &stem, MAX_VOICE_LINE_BYTES, None).await?;
        let download = DownloadedAudio {
            path,
            title: Some(line.name.clone()),
            source_id: SOURCE_ID.into(),
            source_url: line.audio_url.clone(),
            license: source.license,
            attribution: Some(voice_line_attribution(&agent.name, &line, &page.page_url)),
            suggested_tags: voice_line_tags(agent, &line),
        };
        Ok((line, download))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sounder_model::AgentAbility;

    fn agent(id: &str, name: &str) -> ValorantAgent {
        ValorantAgent {
            id: id.into(),
            name: name.into(),
            role: "duelist".into(),
            uuid: None,
            icon_url: None,
            abilities: vec![AgentAbility { slot: "Ultimate".into(), name: "Gale Force".into() }],
        }
    }

    #[test]
    fn agent_titles() {
        assert_eq!(wiki_agent_title("kay-o", "KAY/O").as_deref(), Some("KAYO"));
        assert_eq!(wiki_agent_title("jett", "Jett").as_deref(), Some("Jett"));
        assert_eq!(wiki_agent_title("new", "New/Agent").as_deref(), Some("NewAgent"));
        assert_eq!(wiki_agent_title("x", "Mr. O'Neil-Smith  Jr").as_deref(), Some("Mr. O'Neil-Smith Jr"));
        assert_eq!(wiki_agent_title("x", "a&b=c?d#e").as_deref(), Some("abcde"));
        assert_eq!(wiki_agent_title("x", "/?#"), None);
    }

    #[test]
    fn keys_drop_the_cache_buster() {
        assert_eq!(voice_line_key(" https://h.example/v/X.mp3/revision/latest?cb=1#x "), "https://h.example/v/X.mp3/revision/latest");
        assert_eq!(voice_line_key("not a url"), "not a url");
    }

    #[test]
    fn tags_and_attribution() {
        let a = agent("jett", "Jett");
        let line = VoiceLine {
            id: "L.mp3".into(),
            name: "Hi".into(),
            transcript: Some("Hi".into()),
            section: vec!["Kill".into()],
            line_type: Some("kill".into()),
            audio_url: "https://static.wikia.nocookie.net/valorant/images/a/ab/L.mp3/revision/latest".into(),
            file_page_url: Some("https://valorant.fandom.com/wiki/File:L.mp3".into()),
            take: None,
            clip_id: None,
        };
        let tags = voice_line_tags(&a, &line);
        assert_eq!(tags[&Facet::Category], vec!["valorant"]);
        assert_eq!(tags[&Facet::Agent], vec!["jett"]);
        assert_eq!(tags[&Facet::Role], vec!["duelist"]);
        assert_eq!(tags[&Facet::LineType], vec!["kill"]);
        assert_eq!(tags[&Facet::Language], vec!["en"]);
        let no_type = VoiceLine { line_type: None, ..line.clone() };
        assert!(!voice_line_tags(&ValorantAgent { role: "bogus".into(), ..a.clone() }, &no_type).contains_key(&Facet::Role));
        assert!(!voice_line_tags(&a, &no_type).contains_key(&Facet::LineType));
        let attr = voice_line_attribution("Jett", &line, "https://valorant.fandom.com/wiki/Jett/Quotes");
        assert!(attr.contains("© Riot Games") && attr.contains("File:L.mp3") && attr.contains("personal use"), "{attr}");
        assert_eq!(ultimate_name(&a), Some("Gale Force"));
    }

    #[test]
    fn api_responses() {
        let ok = r#"{"parse":{"title":"Jett/Quotes","text":"<p>x</p>","sections":[{"anchor":"Let's_Go","line":"Let&#39;s <i>Go</i>"}]}}"#;
        let page = parse_api_response(ok).unwrap_or_else(|e| panic!("{e}")).unwrap_or_else(|| panic!("page"));
        assert_eq!(page.html, "<p>x</p>");
        assert_eq!(page.sections, vec![("Let's_Go".to_string(), "Let's Go".to_string())]);
        let v1 = r#"{"parse":{"text":{"*":"<p>y</p>"}}}"#;
        assert_eq!(parse_api_response(v1).ok().flatten().map(|p| p.html).as_deref(), Some("<p>y</p>"));
        assert!(parse_api_response(r#"{"error":{"code":"missingtitle","info":"The page you specified doesn't exist."}}"#).is_ok_and(|p| p.is_none()));
        assert!(matches!(parse_api_response(r#"{"error":{"code":"ratelimited","info":"slow down"}}"#), Err(ContentError::Parse(m)) if m.contains("ratelimited")));
        assert!(matches!(parse_api_response("<!doctype html>"), Err(ContentError::Parse(_))));
        assert!(matches!(parse_api_response("{}"), Err(ContentError::Parse(_))));
    }

    #[test]
    fn cache_expires_and_is_bounded() {
        let cache = WikiCache::default();
        let page = |id: &str| {
            Arc::new(AgentVoiceLines { agent_id: id.into(), agent_name: id.into(), page_url: String::new(), lines: Vec::new(), rights_notice: String::new() })
        };
        cache.put("jett", page("jett"));
        assert_eq!(cache.get("jett").map(|p| p.agent_id.clone()).as_deref(), Some("jett"));
        assert!(cache.get("sage").is_none());
        for i in 0..20 {
            cache.put(&format!("a{i}"), page("x"));
        }
        assert_eq!(cache.len(), CACHE_MAX_PAGES);
        assert!(cache.get("jett").is_none(), "the oldest entry is evicted");
        assert!(cache.get("a19").is_some());
        // Expired entries are not served (skipped when the monotonic clock is younger than the TTL).
        if let Some(old) = Instant::now().checked_sub(CACHE_TTL + Duration::from_secs(1)) {
            if let Some(entry) = cache.pages.lock().unwrap_or_else(|e| e.into_inner()).get_mut("a19") {
                entry.0 = old;
            }
            assert!(cache.get("a19").is_none());
        }
    }
}
