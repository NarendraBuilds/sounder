//! Freesound API v2: search, sound lookup, license mapping and attribution.
//!
//! * Search: `GET {base}/search/` (falls back to the older `{base}/search/text/` on 404) with
//!   `query`, `filter=duration:[0 TO 30]`, `page`, `page_size=30`, `fields=…` and the header
//!   `Authorization: Token <key>`.
//! * Download: `GET {base}/sounds/<id>/` then the `preview-hq-mp3` URL (previews need no OAuth;
//!   original files do, so Sounder imports the HQ preview).
//! * Licenses come as names ("Attribution", "Attribution NonCommercial", "Creative Commons 0") or,
//!   in older responses, as deed URLs (`http://creativecommons.org/licenses/by/3.0/`).

use std::path::Path;
use std::time::Duration;

use reqwest::StatusCode;
use serde_json::Value;
use sounder_model::{FreesoundHit, FreesoundPage, License};
use url::Url;

use crate::{ContentError, ContentService, DownloadedAudio, MAX_DOWNLOAD_BYTES, Result, data, http, tags};

/// Hits per page requested from the API.
pub const PAGE_SIZE: u32 = 30;
/// Search filter: only short sounds.
pub const DURATION_FILTER: &str = "duration:[0 TO 30]";
const FIELDS: &str = "id,name,username,duration,license,previews,url,tags";
const API_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_API_BYTES: u64 = 4 * 1024 * 1024;
const SOURCE_ID: &str = "freesound";

/// Map a Freesound license (name or deed URL) to the clip license.
///
/// CC0 → [`License::Cc0`], Attribution → [`License::CcBy`], Attribution NonCommercial →
/// [`License::CcByNc`]; Sampling+ and anything unrecognised → [`License::Unknown`].
pub fn map_license(license: &str) -> License {
    match classify_license(license).0 {
        Kind::Cc0 => License::Cc0,
        Kind::By => License::CcBy,
        Kind::ByNc => License::CcByNc,
        Kind::SamplingPlus | Kind::Other => License::Unknown,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Cc0,
    By,
    ByNc,
    SamplingPlus,
    Other,
}

/// (kind, version from a deed URL)
fn classify_license(license: &str) -> (Kind, Option<String>) {
    let lower = license.trim().to_ascii_lowercase();
    if lower.contains("creativecommons.org") {
        let path: Vec<&str> = lower
            .split("creativecommons.org")
            .nth(1)
            .unwrap_or("")
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        let version = path.get(2).filter(|v| v.chars().all(|c| c.is_ascii_digit() || c == '.')).map(|v| v.to_string());
        let kind = match (path.first().copied(), path.get(1).copied()) {
            (Some("publicdomain"), Some("zero")) => Kind::Cc0,
            (Some("licenses"), Some("by")) => Kind::By,
            (Some("licenses"), Some("by-nc")) => Kind::ByNc,
            (Some("licenses"), Some("sampling+")) => Kind::SamplingPlus,
            _ => Kind::Other,
        };
        let version = if kind == Kind::Cc0 { version.or(Some("1.0".into())) } else { version };
        return (kind, version);
    }
    let compact: String = lower.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '+').collect();
    let kind = if compact == "cc0" || compact.starts_with("creativecommons0") || compact.contains("publicdomain") || compact.contains("zero") {
        Kind::Cc0
    } else if compact.starts_with("attributionnoncommercial") || compact.starts_with("ccbync") || compact.starts_with("bync") {
        Kind::ByNc
    } else if compact.starts_with("attribution") || compact == "ccby" || compact == "by" {
        Kind::By
    } else if compact.starts_with("sampling+") || compact.starts_with("samplingplus") {
        Kind::SamplingPlus
    } else {
        Kind::Other
    };
    (kind, if kind == Kind::Cc0 { Some("1.0".into()) } else { None })
}

/// Deed URL for a Freesound license (https; versionless when only a name is known).
pub fn license_url(license: &str) -> String {
    let trimmed = license.trim();
    if trimmed.to_ascii_lowercase().contains("creativecommons.org") {
        let rest = trimmed.split_once("://").map_or(trimmed, |(_, r)| r);
        let mut u = format!("https://{rest}");
        if !u.ends_with('/') {
            u.push('/');
        }
        return u;
    }
    match classify_license(trimmed).0 {
        Kind::Cc0 => "https://creativecommons.org/publicdomain/zero/1.0/".into(),
        Kind::By => "https://creativecommons.org/licenses/by/".into(),
        Kind::ByNc => "https://creativecommons.org/licenses/by-nc/".into(),
        Kind::SamplingPlus => "https://creativecommons.org/licenses/sampling+/1.0/".into(),
        Kind::Other => String::new(),
    }
}

/// Short display name: `CC0 1.0`, `CC BY 4.0`, `CC BY-NC` (version only when known).
pub fn license_name(license: &str) -> String {
    let (kind, version) = classify_license(license);
    let base = match kind {
        Kind::Cc0 => "CC0",
        Kind::By => "CC BY",
        Kind::ByNc => "CC BY-NC",
        Kind::SamplingPlus => "Sampling+",
        Kind::Other => {
            let t = license.trim();
            return if t.is_empty() { "unknown license".into() } else { t.to_string() };
        }
    };
    match version {
        Some(v) => format!("{base} {v}"),
        None => base.to_string(),
    }
}

/// Attribution string stored with the clip:
/// `"<name>" by <username> (https://freesound.org/s/<id>/) — <license name>`.
pub fn attribution(name: &str, username: &str, id: u64, license: &str) -> String {
    format!("\"{}\" by {} (https://freesound.org/s/{id}/) — {}", name.trim(), username.trim(), license_name(license))
}

/// Sound id from a Freesound URL: `freesound.org/people/<user>/sounds/<id>/`, `freesound.org/s/<id>/`,
/// `freesound.org/embed/sound/iframe/<id>/…`, API `…/apiv2/sounds/<id>/` and CDN previews
/// (`cdn.freesound.org/previews/<n>/<id>_<uid>-hq.mp3`).
pub fn freesound_sound_id(url: &str) -> Option<u64> {
    let u = crate::classify::parse_web_url(url)?;
    let host = u.host_str()?.to_ascii_lowercase();
    if host != "freesound.org" && !host.ends_with(".freesound.org") {
        return None;
    }
    let segs: Vec<&str> = u.path_segments()?.filter(|s| !s.is_empty()).collect();
    let num = |s: &str| s.parse::<u64>().ok().filter(|&n| n > 0);
    if segs.first() == Some(&"previews") {
        let file = segs.last()?;
        return num(file.split(['_', '.', '-']).next()?);
    }
    for (i, s) in segs.iter().enumerate() {
        match *s {
            "sounds" | "s" => {
                if let Some(id) = segs.get(i + 1).and_then(|n| num(n)) {
                    return Some(id);
                }
            }
            "iframe" => return segs.get(i + 1).and_then(|n| num(n)),
            _ => {}
        }
    }
    None
}

/// Build a hit from one API result object. `None` when required fields are missing.
fn hit_from_json(v: &Value) -> Option<FreesoundHit> {
    let id = v.get("id")?.as_u64()?;
    let name = v.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let name = if name.is_empty() { format!("Freesound #{id}") } else { name };
    let username = v.get("username").and_then(Value::as_str).unwrap_or("unknown").trim().to_string();
    let license_raw = v.get("license").and_then(Value::as_str).unwrap_or("").to_string();
    let previews = v.get("previews");
    let preview_url = ["preview-hq-mp3", "preview-lq-mp3", "preview-hq-ogg", "preview-lq-ogg"]
        .iter()
        .find_map(|k| previews.and_then(|p| p.get(*k)).and_then(Value::as_str).filter(|s| s.starts_with("http")))?
        .to_string();
    let page_url = v
        .get("url")
        .and_then(Value::as_str)
        .filter(|s| s.starts_with("http"))
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://freesound.org/s/{id}/"));
    let tags = v
        .get("tags")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let duration_s = v.get("duration").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    Some(FreesoundHit {
        id,
        attribution: attribution(&name, &username, id, &license_raw),
        license: map_license(&license_raw),
        license_url: license_url(&license_raw),
        name,
        username,
        duration_s,
        preview_url,
        page_url,
        tags,
    })
}

/// Parse a search response (`{count, next, previous, results}`). Results without a preview are skipped.
pub fn parse_search_page(json: &str, page: u32) -> Result<FreesoundPage> {
    let v: Value = serde_json::from_str(json).map_err(|e| ContentError::Parse(format!("Freesound search: {e}")))?;
    let results = v
        .get("results")
        .and_then(Value::as_array)
        .ok_or_else(|| ContentError::Parse("Freesound search: no `results` list".into()))?;
    let count = v.get("count").and_then(Value::as_u64).unwrap_or(results.len() as u64);
    Ok(FreesoundPage {
        count: u32::try_from(count).unwrap_or(u32::MAX),
        page,
        hits: results.iter().filter_map(hit_from_json).collect(),
    })
}

/// Parse a single-sound response (`GET /sounds/<id>/`).
pub fn parse_sound(json: &str) -> Result<FreesoundHit> {
    let v: Value = serde_json::from_str(json).map_err(|e| ContentError::Parse(format!("Freesound sound: {e}")))?;
    hit_from_json(&v).ok_or_else(|| ContentError::Parse("Freesound sound: missing id or preview".into()))
}

enum ApiOutcome {
    Ok(String),
    NotFound,
}

impl ContentService {
    fn check_freesound_enabled(&self) -> Result<()> {
        match self.source(SOURCE_ID) {
            Some(s) if !s.enabled => Err(ContentError::SourceDisabled(s.name)),
            _ => Ok(()),
        }
    }

    async fn freesound_get(&self, api_key: &str, url: Url) -> Result<ApiOutcome> {
        let req = self.client.get(url).header("Authorization", format!("Token {api_key}")).header("Accept", "application/json");
        let mut resp = http::send(req, API_TIMEOUT).await?;
        match resp.status() {
            s if s.is_success() => {
                let body = http::read_capped(&mut resp, MAX_API_BYTES).await?;
                Ok(ApiOutcome::Ok(String::from_utf8_lossy(&body).into_owned()))
            }
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(ContentError::ApiKeyRequired),
            StatusCode::NOT_FOUND => Ok(ApiOutcome::NotFound),
            StatusCode::TOO_MANY_REQUESTS => Err(ContentError::Network("Freesound rate limit reached; try again later".into())),
            s => Err(ContentError::Network(format!("Freesound returned HTTP {}", s.as_u16()))),
        }
    }

    fn freesound_url(&self, path: &str) -> Result<Url> {
        let base = self.endpoints.freesound_api.trim_end_matches('/');
        Url::parse(&format!("{base}/{path}")).map_err(|e| ContentError::Parse(format!("Freesound API URL: {e}")))
    }

    pub(crate) async fn freesound_search_impl(&self, api_key: &str, query: &str, page: u32) -> Result<FreesoundPage> {
        self.check_freesound_enabled()?;
        let api_key = api_key.trim();
        if api_key.is_empty() {
            return Err(ContentError::ApiKeyRequired);
        }
        let page = page.max(1);
        for path in ["search/", "search/text/"] {
            let mut url = self.freesound_url(path)?;
            url.query_pairs_mut()
                .append_pair("query", query.trim())
                .append_pair("filter", DURATION_FILTER)
                .append_pair("page", &page.to_string())
                .append_pair("page_size", &PAGE_SIZE.to_string())
                .append_pair("fields", FIELDS);
            match self.freesound_get(api_key, url).await? {
                ApiOutcome::Ok(body) => return parse_search_page(&body, page),
                ApiOutcome::NotFound => continue,
            }
        }
        if page > 1 {
            // Freesound answers 404 for pages past the end.
            return Ok(FreesoundPage { count: 0, page, hits: Vec::new() });
        }
        Err(ContentError::Network("Freesound search endpoint not found".into()))
    }

    pub(crate) async fn freesound_download_impl(&self, api_key: &str, sound_id: u64, dest_dir: &Path) -> Result<DownloadedAudio> {
        self.check_freesound_enabled()?;
        let api_key = api_key.trim();
        if api_key.is_empty() {
            return Err(ContentError::ApiKeyRequired);
        }
        let mut url = self.freesound_url(&format!("sounds/{sound_id}/"))?;
        url.query_pairs_mut().append_pair("fields", FIELDS);
        let hit = match self.freesound_get(api_key, url).await? {
            ApiOutcome::Ok(body) => parse_sound(&body)?,
            ApiOutcome::NotFound => return Err(ContentError::Unsupported(format!("Freesound sound {sound_id} doesn't exist"))),
        };
        let preview = Url::parse(&hit.preview_url).map_err(|e| ContentError::Parse(format!("Freesound preview URL: {e}")))?;
        // The preview CDN needs no token; don't send the key to it.
        let path = http::download_audio(&self.client, &preview, dest_dir, &format!("freesound-{sound_id}"), MAX_DOWNLOAD_BYTES, None).await?;
        let defaults = self.source(SOURCE_ID).map(|s| s.default_tags).unwrap_or_default();
        let suggested = tags::suggest_tags(&defaults, Some(&hit.name), &hit.tags, data::bundled_agents());
        Ok(DownloadedAudio {
            path,
            title: Some(hit.name.clone()),
            source_id: SOURCE_ID.into(),
            source_url: hit.page_url.clone(),
            license: hit.license,
            attribution: Some(hit.attribution.clone()),
            suggested_tags: suggested,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn license_names_and_urls() {
        assert_eq!(map_license("Creative Commons 0"), License::Cc0);
        assert_eq!(map_license("Attribution"), License::CcBy);
        assert_eq!(map_license("Attribution NonCommercial"), License::CcByNc);
        assert_eq!(map_license("Attribution Noncommercial"), License::CcByNc);
        assert_eq!(map_license("Sampling+"), License::Unknown);
        assert_eq!(map_license(""), License::Unknown);
        assert_eq!(map_license("http://creativecommons.org/publicdomain/zero/1.0/"), License::Cc0);
        assert_eq!(map_license("https://creativecommons.org/licenses/by/4.0/"), License::CcBy);
        assert_eq!(map_license("http://creativecommons.org/licenses/by-nc/3.0/"), License::CcByNc);
        assert_eq!(map_license("http://creativecommons.org/licenses/sampling+/1.0/"), License::Unknown);
        assert_eq!(map_license("http://creativecommons.org/licenses/by-sa/4.0/"), License::Unknown);

        assert_eq!(license_url("Attribution"), "https://creativecommons.org/licenses/by/");
        assert_eq!(license_url("http://creativecommons.org/licenses/by/3.0"), "https://creativecommons.org/licenses/by/3.0/");
        assert_eq!(license_url("Creative Commons 0"), "https://creativecommons.org/publicdomain/zero/1.0/");
        assert_eq!(license_url("Weird"), "");

        assert_eq!(license_name("Creative Commons 0"), "CC0 1.0");
        assert_eq!(license_name("Attribution"), "CC BY");
        assert_eq!(license_name("http://creativecommons.org/licenses/by/3.0/"), "CC BY 3.0");
        assert_eq!(license_name("https://creativecommons.org/licenses/by-nc/4.0/"), "CC BY-NC 4.0");
        assert_eq!(license_name("http://creativecommons.org/publicdomain/zero/1.0/"), "CC0 1.0");
    }

    #[test]
    fn attribution_format() {
        assert_eq!(
            attribution("Sad Trombone.wav", "Benboncan", 73581, "Attribution"),
            "\"Sad Trombone.wav\" by Benboncan (https://freesound.org/s/73581/) — CC BY"
        );
    }

    #[test]
    fn sound_ids_from_urls() {
        assert_eq!(freesound_sound_id("https://freesound.org/people/Benboncan/sounds/73581/"), Some(73581));
        assert_eq!(freesound_sound_id("freesound.org/s/73581"), Some(73581));
        assert_eq!(freesound_sound_id("https://cdn.freesound.org/previews/73/73581_634166-hq.mp3"), Some(73581));
        assert_eq!(freesound_sound_id("https://freesound.org/apiv2/sounds/73581/"), Some(73581));
        assert_eq!(freesound_sound_id("https://freesound.org/embed/sound/iframe/73581/simple/medium/"), Some(73581));
        assert_eq!(freesound_sound_id("https://freesound.org/search/?q=trombone"), None);
        assert_eq!(freesound_sound_id("https://freesound.org/people/Benboncan/"), None);
        assert_eq!(freesound_sound_id("https://example.com/sounds/1/"), None);
    }
}
