//! Valorant voice lines from the Valorant Wiki (Fandom), source `valorant-wiki`.
//!
//! Each agent has a `<Agent>/Quotes` page listing its lines with an audio player per line. Sounder
//! reads the page through the MediaWiki parse API
//! (`api.php?action=parse&page=Jett/Quotes&prop=text|sections&format=json&formatversion=2`), which
//! answers with the rendered HTML; the article pages themselves answer bots with HTTP 403.
//!
//! * Lines are extracted in page order (see [`extract`]); only `<audio>` URLs under
//!   [`Endpoints::valorant_wiki_audio`](crate::Endpoints) (`https://static.wikia.nocookie.net/valorant/`)
//!   are kept, each once. Parsing runs on a blocking thread and is bounded (see [`dom`]).
//! * Lines kept on the page's own subpages (Reyna's `Reyna/Quotes/Empress`: the ultimate form's
//!   lines) are fetched too, one request per second, and listed after the page's own lines with
//!   the subpage named in their top heading ("Abilities (Empress)").
//! * A line whose file is named after another agent (`BrimstoneAllyKAYOChat.mp3` on KAY/O's page)
//!   is that agent's ([`VoiceLine::speaker_id`]) and is tagged with that agent.
//! * Parsed pages are cached in memory for 30 minutes (8 pages at most).
//! * Previews take line *ids*; downloads take the lines listed by this module. Audio is only
//!   fetched from URLs under the audio prefix (checked again before every request, redirects
//!   included), never from a URL supplied by the UI.
//! * The registry kill-switch (`enabled: false`) blocks listing, previews and downloads. Shipped
//!   builds use the bundled registry, so flipping it there needs an app update.
//!
//! The audio is © Riot Games: personal use, downloaded from the wiki's CDN to the user's PC,
//! never hosted by Sounder.

pub(crate) mod dom;
pub(crate) mod extract;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use sounder_model::{AgentVoiceLines, Facet, IntegrationMode, SourceInfo, ValorantAgent, VoiceLine};
use url::Url;

use crate::files::{looks_like_text_document, sanitize_stem, sniff_audio};
use crate::html::{collapse_ws, decode_entities, strip_tags};
use crate::rights::rights_notice;
use crate::{ContentError, ContentService, DownloadedAudio, Endpoints, Result, http};

/// Registry id of the Valorant Wiki (`data/sources.yaml`).
pub const SOURCE_ID: &str = "valorant-wiki";
/// Largest voice-line file Sounder downloads (real lines are 20–300 KB).
pub const MAX_VOICE_LINE_BYTES: u64 = 8 * 1024 * 1024;

const PAGE_MAX_BYTES: u64 = 8 * 1024 * 1024;
const PAGE_TIMEOUT: Duration = Duration::from_secs(30);
/// Preview requests (connect → whole body).
const AUDIO_TIMEOUT: Duration = Duration::from_secs(30);
/// Downloading one line for import: a stalled server mustn't hold a download slot for minutes.
const LINE_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
/// Pause before each subpage request (the wiki is read at about one request per second).
const SUBPAGE_DELAY: Duration = Duration::from_secs(1);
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

/// The allowed audio prefix of `endpoints`, normalized (absolute, ending in `/`; empty when invalid,
/// which allows nothing).
pub(crate) fn audio_prefix(endpoints: &Endpoints) -> String {
    match Url::parse(endpoints.valorant_wiki_audio.trim()) {
        Ok(u) if u.as_str().ends_with('/') => u.to_string(),
        Ok(u) => format!("{u}/"),
        Err(_) => String::new(),
    }
}

/// The agent speaking a line when it's another agent than the page's: Riot names interaction
/// files after the speaker, then `Ally`/`Enemy` (`BrimstoneAllyKAYOChat.mp3` on KAY/O's page is
/// Brimstone's reply). Matched against the bundled agents; the longest name wins.
fn line_speaker(audio_url: &str, page_agent_id: &str) -> Option<String> {
    let file = Url::parse(audio_url).ok().and_then(|u| extract::audio_file_name(&u))?;
    crate::data::bundled_agents()
        .iter()
        .filter(|a| a.id != page_agent_id)
        .filter_map(|a| {
            let name: String = wiki_agent_title(&a.id, &a.name)?.chars().filter(|c| c.is_alphanumeric()).collect();
            let rest = file.strip_prefix(name.as_str())?;
            (!name.is_empty() && (rest.starts_with("Ally") || rest.starts_with("Enemy"))).then(|| (name.len(), a.id.clone()))
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, id)| id)
}

/// The agent whose voice `line` is: its [`VoiceLine::speaker_id`] when that's a known agent,
/// else the page's `agent`.
fn speaker<'a>(agent: &'a ValorantAgent, line: &VoiceLine) -> &'a ValorantAgent {
    line.speaker_id
        .as_deref()
        .filter(|id| *id != agent.id)
        .and_then(|id| crate::data::bundled_agents().iter().find(|a| a.id == id))
        .unwrap_or(agent)
}

/// Should an imported line of `agent`'s page carry the fair-play `misleading` flag (PRD §8.2)?
/// Spike lines ("Spike planted", "Spike spotted A") and ping/"spotted" callouts sound like real
/// game information to teammates. Killjoy's page names its Pings section after her ("Killjoy"),
/// so a top-level heading that is the agent's own name counts as Pings.
pub fn voice_line_misleading(agent: &ValorantAgent, line: &VoiceLine) -> bool {
    let own_name = |heading: &String| {
        let w = extract::words(heading);
        !w.is_empty()
            && (w == extract::words(&agent.name) || wiki_agent_title(&agent.id, &agent.name).is_some_and(|t| w == extract::words(&t)))
    };
    line.line_type.as_deref() == Some("spike")
        || line.section.first().is_some_and(own_name)
        || line.section.iter().any(|s| extract::words(s).iter().any(|w| matches!(w.as_str(), "ping" | "pings" | "spotted")))
}

/// Tags for an imported line: `category: valorant`, the speaking agent (the page's agent, or the
/// other agent of an interaction, see [`VoiceLine::speaker_id`]), its role, the line type and
/// `language: en` (the quotes pages are the English voice-over).
pub fn voice_line_tags(agent: &ValorantAgent, line: &VoiceLine) -> BTreeMap<Facet, Vec<String>> {
    let agent = speaker(agent, line);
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
        audio_prefix(&self.endpoints)
    }

    /// The article URL of `page_title`.
    fn wiki_page_url(&self, page_title: &str) -> Result<Url> {
        self.wiki_api()?.join(&format!("/wiki/{}", page_title.replace(' ', "_"))).map_err(|e| ContentError::Parse(e.to_string()))
    }

    /// Fetch and read one quotes page (or subpage). `Ok(None)` when it doesn't exist.
    async fn fetch_quotes(&self, page_title: &str, ultimate: Option<String>) -> Result<Option<extract::Extracted>> {
        let page_url = self.wiki_page_url(page_title)?;
        let mut api = self.wiki_api()?;
        api.query_pairs_mut()
            .append_pair("action", "parse")
            .append_pair("page", page_title)
            .append_pair("prop", "text|sections")
            .append_pair("format", "json")
            .append_pair("formatversion", "2")
            .append_pair("redirects", "1")
            .append_pair("disableeditsection", "1")
            .append_pair("disabletoc", "1")
            .append_pair("disablelimitreport", "1");
        let text = http::get_text(&self.client, api.as_str(), PAGE_MAX_BYTES, PAGE_TIMEOUT, &[("Accept", "application/json")]).await?;
        let Some(page) = parse_api_response(&text)? else { return Ok(None) };
        let (prefix, title) = (self.wiki_audio_prefix(), page_title.to_string());
        // CPU work (milliseconds for a real page, bounded for broken ones): off the async workers.
        let ex = tokio::task::spawn_blocking(move || {
            let page = extract::Page { title: &title, html: &page.html, sections: &page.sections, base: &page_url };
            extract::extract_lines(&page, &prefix, ultimate.as_deref())
        })
        .await
        .map_err(|e| ContentError::Parse(format!("reading the {page_title} page failed ({e})")))?;
        if ex.truncated {
            return Err(ContentError::Parse(format!("the {page_title} page is too large or too deeply nested to read")));
        }
        if ex.lines.is_empty() && ex.audio_elements > 0 {
            return Err(ContentError::Parse(format!(
                "the {page_title} page has {} audio players but none Sounder can read",
                ex.audio_elements
            )));
        }
        Ok(Some(ex))
    }

    async fn fetch_wiki_lines(&self, agent: &ValorantAgent, title: &str, source: &SourceInfo) -> Result<AgentVoiceLines> {
        let page_title = format!("{title}/Quotes");
        let page_url = self.wiki_page_url(&page_title)?;
        let mut lines = Vec::new();
        if let Some(main) = self.fetch_quotes(&page_title, ultimate_name(agent).map(str::to_string)).await? {
            lines = main.lines;
            for sub in &main.subpages {
                tokio::time::sleep(SUBPAGE_DELAY).await;
                match self.fetch_quotes(sub, main.ultimate.clone()).await {
                    Ok(Some(ex)) => merge_subpage(&mut lines, sub, ex.lines, main.ultimate.as_deref()),
                    Ok(None) => {}
                    // An unreadable subpage shouldn't hide the page's own lines.
                    Err(ContentError::Parse(m)) => tracing::warn!("skipping wiki subpage {sub}: {m}"),
                    Err(e) => return Err(e),
                }
            }
        }
        for line in &mut lines {
            line.speaker_id = line_speaker(&line.audio_url, &agent.id);
        }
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

    /// The line's audio URL, when it's under the allowed audio prefix.
    fn allowed_audio_url(&self, line: &VoiceLine) -> Result<Url> {
        Url::parse(&line.audio_url)
            .ok()
            .filter(|u| extract::is_allowed_audio(u, &self.wiki_audio_prefix()))
            .ok_or_else(|| ContentError::Unsupported("this voice line isn't hosted on the Valorant Wiki".into()))
    }

    /// The validated audio URL of one line of the (cached) page.
    async fn wiki_line_url(&self, agent: &ValorantAgent, line_id: &str) -> Result<Url> {
        let (_, page) = self.wiki_page(agent, false).await?;
        let line = page
            .lines
            .iter()
            .find(|l| l.id == line_id)
            .ok_or_else(|| ContentError::Unsupported(format!("{line_id} is no longer on {}'s quotes page", agent.name)))?;
        self.allowed_audio_url(line)
    }

    pub(crate) async fn agent_voice_lines_impl(&self, agent: &ValorantAgent, refresh: bool) -> Result<AgentVoiceLines> {
        let (_, page) = self.wiki_page(agent, refresh).await?;
        Ok((*page).clone())
    }

    pub(crate) async fn voice_line_audio_impl(&self, agent: &ValorantAgent, line_id: &str) -> Result<Vec<u8>> {
        let url = self.wiki_line_url(agent, line_id).await?;
        let mut resp = http::send(self.wiki_audio_client.get(url), AUDIO_TIMEOUT).await?;
        // The client only follows redirects within the prefix; check the final URL anyway.
        if resp.status().is_redirection() || !extract::is_allowed_audio(resp.url(), &self.wiki_audio_prefix()) {
            return Err(http::refused_redirect());
        }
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

    pub(crate) async fn download_voice_line_impl(&self, agent: &ValorantAgent, line: &VoiceLine, dest_dir: &Path) -> Result<DownloadedAudio> {
        let source = self.wiki_source()?;
        let url = self.allowed_audio_url(line)?;
        let title = wiki_agent_title(&agent.id, &agent.name)
            .ok_or_else(|| ContentError::Unsupported(format!("no wiki page is known for agent {:?}", agent.id)))?;
        let page_url = self.wiki_page_url(&format!("{title}/Quotes"))?;
        let file = extract::audio_file_name(&url).unwrap_or_else(|| line.id.clone());
        let stem = sanitize_stem(file.rsplit_once('.').map_or(file.as_str(), |(s, _)| s));
        let path =
            http::download_audio_within(&self.wiki_audio_client, &url, dest_dir, &stem, MAX_VOICE_LINE_BYTES, None, LINE_DOWNLOAD_TIMEOUT).await?;
        Ok(DownloadedAudio {
            path,
            title: Some(line.name.clone()),
            source_id: SOURCE_ID.into(),
            source_url: line.audio_url.clone(),
            license: source.license,
            attribution: Some(voice_line_attribution(&speaker(agent, line).name, line, page_url.as_str())),
            suggested_tags: voice_line_tags(agent, line),
        })
    }
}

/// Add a subpage's lines (`Reyna/Quotes/Empress`) after the page's own: each audio file once,
/// under a top heading that names the subpage ("Abilities (Empress)", typed again with the page's
/// ultimate), with ids that stay unique.
fn merge_subpage(lines: &mut Vec<VoiceLine>, subpage: &str, extra: Vec<VoiceLine>, ultimate: Option<&str>) {
    let label = subpage.rsplit('/').next().unwrap_or(subpage).trim();
    let mut urls: HashSet<String> = lines.iter().map(|l| l.audio_url.clone()).collect();
    let mut ids: HashSet<String> = lines.iter().map(|l| l.id.clone()).collect();
    for mut line in extra {
        if !urls.insert(line.audio_url.clone()) {
            continue;
        }
        match line.section.first_mut() {
            Some(top) => *top = format!("{top} ({label})"),
            None => line.section.push(label.to_string()),
        }
        line.line_type = extract::line_type(&line.section, ultimate).map(str::to_string);
        let base = line.id.clone();
        let mut k = 2;
        while !ids.insert(line.id.clone()) {
            line.id = format!("{base}~{k}");
            k += 1;
        }
        lines.push(line);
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
            speaker_id: None,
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

    fn line_at(file: &str, section: &[&str], line_type: Option<&str>) -> VoiceLine {
        VoiceLine {
            id: file.into(),
            name: file.into(),
            transcript: None,
            section: section.iter().map(|s| s.to_string()).collect(),
            line_type: line_type.map(str::to_string),
            audio_url: format!("https://static.wikia.nocookie.net/valorant/images/a/ab/{file}/revision/latest"),
            file_page_url: None,
            take: None,
            speaker_id: None,
            clip_id: None,
        }
    }

    #[test]
    fn other_agents_replies_are_theirs() {
        let url = |f: &str| line_at(f, &[], None).audio_url;
        assert_eq!(line_speaker(&url("BrimstoneAllyKAYOChat1.mp3"), "kay-o").as_deref(), Some("brimstone"));
        assert_eq!(line_speaker(&url("KAYOAllyBreezeChat.mp3"), "breeze").as_deref(), Some("kay-o"));
        assert_eq!(line_speaker(&url("SageEnemyBreezeKill.mp3"), "breeze").as_deref(), Some("sage"));
        // The page's own agent, other names and files without Ally/Enemy after the name.
        assert_eq!(line_speaker(&url("SageAllyJettChat.mp3"), "sage"), None);
        assert_eq!(line_speaker(&url("BreezeAllySageChat.mp3"), "breeze"), None);
        assert_eq!(line_speaker(&url("VoicemailBrimstone01.mp3"), "brimstone"), None);
        assert_eq!(line_speaker(&url("SageUltAllyCast.mp3"), "breeze"), None);
        assert_eq!(line_speaker("not a url", "breeze"), None);

        let breeze = agent("breeze", "Breeze");
        let reply = VoiceLine { speaker_id: Some("sage".into()), ..line_at("SageAllyBreezeChat.mp3", &["Interactions"], Some("agent-interaction")) };
        let tags = voice_line_tags(&breeze, &reply);
        assert_eq!(tags[&Facet::Agent], vec!["sage"]);
        assert_eq!(tags[&Facet::Role], vec!["sentinel"]);
        assert_eq!(tags[&Facet::LineType], vec!["agent-interaction"]);
        // An unknown speaker id keeps the page's agent.
        let unknown = VoiceLine { speaker_id: Some("nobody".into()), ..reply };
        assert_eq!(voice_line_tags(&breeze, &unknown)[&Facet::Agent], vec!["breeze"]);
    }

    #[test]
    fn spike_and_ping_lines_are_misleading() {
        let jett = agent("jett", "Jett");
        assert!(voice_line_misleading(&jett, &line_at("A.mp3", &["Spike", "Planted"], Some("spike"))));
        assert!(voice_line_misleading(&jett, &line_at("B.mp3", &["Pings", "Enemy spotted"], None)));
        assert!(voice_line_misleading(&jett, &line_at("C.mp3", &["Radio", "Spotted"], None)));
        assert!(!voice_line_misleading(&jett, &line_at("D.mp3", &["Kill", "Headshot"], Some("kill"))));
        assert!(!voice_line_misleading(&jett, &line_at("E.mp3", &["Abilities", "Gale Force", "Ally Cast"], Some("ultimate"))));
        assert!(!voice_line_misleading(&jett, &line_at("F.mp3", &["Shopping"], None)));
    }

    /// Killjoy's page titles its Pings section "Killjoy"; KAY/O's would be "KAYO".
    #[test]
    fn a_section_named_after_the_agent_is_her_pings() {
        let killjoy = agent("killjoy", "Killjoy");
        for (file, sub) in [("KilljoyPing1.mp3", "Ping"), ("KilljoyOnMyMark1.mp3", "On my mark"), ("KilljoyWatching1.mp3", "Watching"), ("KilljoyPingCaution1.mp3", "Caution")] {
            assert!(voice_line_misleading(&killjoy, &line_at(file, &["Killjoy", sub], None)), "{file}");
        }
        assert!(voice_line_misleading(&killjoy, &line_at("KilljoyPing3.mp3", &["Killjoy"], None)));
        let kayo = agent("kay-o", "KAY/O");
        assert!(voice_line_misleading(&kayo, &line_at("KAYOPing1.mp3", &["KAYO", "Watching"], None)));
        assert!(voice_line_misleading(&kayo, &line_at("KAYOPing2.mp3", &["KAY/O"], None)));
        // Another agent's name, or the agent's name below the top level (an interaction), isn't Pings.
        assert!(!voice_line_misleading(&killjoy, &line_at("JettX.mp3", &["Jett", "Watching"], None)));
        assert!(!voice_line_misleading(&agent("jett", "Jett"), &line_at("JettY.mp3", &["Killjoy", "Watching"], None)));
        assert!(!voice_line_misleading(&killjoy, &line_at("RazeAllyKilljoyChat.mp3", &["Agent-specific interactions", "Killjoy"], Some("agent-interaction"))));
        assert!(!voice_line_misleading(&killjoy, &line_at("KilljoyKill.mp3", &["Kill"], Some("kill"))));
    }

    #[test]
    fn subpage_lines_follow_under_marked_headings() {
        let mut lines = vec![line_at("BreezeKill.mp3", &["Kill"], Some("kill")), line_at("Shared.mp3", &["Kill"], Some("kill"))];
        let extra = vec![
            line_at("BreezeStormCast.mp3", &["Abilities", "Gale Force", "Ally Cast"], None),
            line_at("BreezeStormEnemy.mp3", &["Abilities", "Gale Force", "Enemy Cast"], None),
            line_at("BreezeStormHop.mp3", &["Abilities", "Hop", "Cast"], None),
            line_at("Shared.mp3", &["Kill"], Some("kill")),
            VoiceLine { audio_url: "https://static.wikia.nocookie.net/valorant/images/b/bc/BreezeKill.mp3/revision/latest".into(), ..line_at("BreezeKill.mp3", &["Kill"], None) },
            line_at("BreezeStormIntro.mp3", &[], None),
        ];
        merge_subpage(&mut lines, "Breeze/Quotes/Storm", extra, Some("Gale Force"));
        let got: Vec<_> = lines.iter().map(|l| (l.id.as_str(), l.section.join(" > "), l.line_type.as_deref())).collect();
        assert_eq!(
            got,
            vec![
                ("BreezeKill.mp3", "Kill".to_string(), Some("kill")),
                ("Shared.mp3", "Kill".to_string(), Some("kill")),
                ("BreezeStormCast.mp3", "Abilities (Storm) > Gale Force > Ally Cast".to_string(), Some("ultimate")),
                ("BreezeStormEnemy.mp3", "Abilities (Storm) > Gale Force > Enemy Cast".to_string(), Some("ultimate-enemy")),
                ("BreezeStormHop.mp3", "Abilities (Storm) > Hop > Cast".to_string(), Some("ability-callout")),
                ("BreezeKill.mp3~2", "Kill (Storm)".to_string(), Some("kill")),
                ("BreezeStormIntro.mp3", "Storm".to_string(), None),
            ]
        );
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
