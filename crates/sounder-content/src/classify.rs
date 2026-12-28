//! Pure URL classification: which importer handles a link and which registry source it belongs to.
//!
//! No network access happens here. Links that match no known site and have no audio file
//! extension are marked [`UrlClass::needs_probe`]; the service then HEADs them (audio
//! `Content-Type` → direct download, otherwise yt-dlp's generic extractor).

use sounder_model::UrlImportMethod;
use url::Url;

use crate::files::audio_extension;
use crate::freesound::freesound_sound_id;

/// How a URL will be imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlClass {
    /// Normalised URL (scheme added, fragment removed, Myinstants `embed/` suffix stripped).
    pub url: String,
    /// Importer.
    pub method: UrlImportMethod,
    /// Registry source id (`myinstants`, `youtube`, `url`, …).
    pub source_id: String,
    /// Why the URL can't be imported (set when `method` is `Unsupported`).
    pub unsupported_reason: Option<String>,
    /// Unknown site without an audio extension: HEAD it to decide between direct and yt-dlp.
    pub needs_probe: bool,
    /// Freesound sound id for Freesound pages / previews.
    pub freesound_id: Option<u64>,
}

/// Parse user input as a web URL: trims, adds `https://` when the scheme is missing, accepts only
/// `http`/`https` with a host, drops the fragment.
pub fn parse_web_url(input: &str) -> Option<Url> {
    let input = input.trim();
    if input.is_empty() || input.chars().any(char::is_whitespace) {
        return None;
    }
    let mut url = match Url::parse(input) {
        Ok(u) => u,
        Err(url::ParseError::RelativeUrlWithoutBase) => Url::parse(&format!("https://{input}")).ok()?,
        Err(_) => return None,
    };
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none_or(|h| h.is_empty()) {
        return None;
    }
    url.set_fragment(None);
    Some(url)
}

fn host_is(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.'))
}

fn host_in(host: &str, domains: &[&str]) -> bool {
    domains.iter().any(|d| host_is(host, d))
}

struct Ctx<'a> {
    url: &'a Url,
    segs: Vec<&'a str>,
}

impl Ctx<'_> {
    fn seg(&self, i: usize) -> Option<&str> {
        self.segs.get(i).copied()
    }
    fn seg_is(&self, i: usize, v: &str) -> bool {
        self.seg(i).is_some_and(|s| s.eq_ignore_ascii_case(v))
    }
    /// Audio extension of the last path segment.
    fn audio_ext(&self) -> Option<String> {
        self.segs.last().and_then(|s| audio_extension(s))
    }
    /// Audio extension of any path segment (Fandom: `/…/Line.ogg/revision/latest`).
    fn any_audio_ext(&self) -> Option<String> {
        self.segs.iter().find_map(|s| audio_extension(s))
    }
    fn query(&self, key: &str) -> Option<String> {
        self.url.query_pairs().find(|(k, _)| k == key).map(|(_, v)| v.into_owned()).filter(|v| !v.trim().is_empty())
    }
}

fn class(url: &Url, method: UrlImportMethod, source: &str) -> UrlClass {
    UrlClass {
        url: url.to_string(),
        method,
        source_id: source.into(),
        unsupported_reason: None,
        needs_probe: false,
        freesound_id: None,
    }
}

fn unsupported(url: &Url, source: &str, reason: &str) -> UrlClass {
    UrlClass { unsupported_reason: Some(reason.into()), ..class(url, UrlImportMethod::Unsupported, source) }
}

const NOT_A_URL: &str = "That's not a web link. Paste an http(s) URL of a single sound or video.";

/// Classify a pasted URL. Never fails: invalid input yields `method: Unsupported`.
pub fn classify_url(input: &str) -> UrlClass {
    let Some(url) = parse_web_url(input) else {
        return UrlClass {
            url: input.trim().to_string(),
            method: UrlImportMethod::Unsupported,
            source_id: "url".into(),
            unsupported_reason: Some(NOT_A_URL.into()),
            needs_probe: false,
            freesound_id: None,
        };
    };
    let host = url.host_str().unwrap_or_default().trim_end_matches('.').to_ascii_lowercase();
    let ctx = Ctx { url: &url, segs: url.path_segments().map(|s| s.filter(|p| !p.is_empty()).collect()).unwrap_or_default() };
    use UrlImportMethod::*;

    // ---- meme soundboards ----
    if host_is(&host, "myinstants.com") {
        if let Some(i) = ctx.segs.iter().position(|s| s.eq_ignore_ascii_case("instant"))
            && ctx.seg(i + 1).is_some()
        {
            // Canonical page URL: drop `embed/` and anything after the slug; keep the language prefix.
            let mut canonical = url.clone();
            let path = format!("/{}/", ctx.segs[..=i + 1].join("/"));
            canonical.set_path(&path);
            canonical.set_query(None);
            return class(&canonical, Myinstants, "myinstants");
        }
        if ctx.audio_ext().is_some() {
            return class(&url, Direct, "myinstants");
        }
        return unsupported(
            &url,
            "myinstants",
            "This is a Myinstants list or search page. Open a single sound's page (…/instant/<name>/) and import that URL.",
        );
    }
    for (domain, source) in [("101soundboards.com", "101soundboards"), ("voicy.network", "voicy"), ("blerp.com", "blerp"), ("tuna.voicemod.net", "voicemod-tuna")] {
        if host_is(&host, domain) {
            // No official download link: direct files when linked, otherwise yt-dlp's generic extractor (best effort).
            return class(&url, if ctx.audio_ext().is_some() { Direct } else { YtDlp }, source);
        }
    }

    // ---- Freesound ----
    if host_is(&host, "freesound.org") {
        if let Some(id) = freesound_sound_id(url.as_str()) {
            return UrlClass { freesound_id: Some(id), ..class(&url, Freesound, "freesound") };
        }
        return unsupported(
            &url,
            "freesound",
            "Open a single Freesound sound (freesound.org/people/<user>/sounds/<id>/) or use the Freesound search in Explore.",
        );
    }

    // ---- video platforms (yt-dlp) ----
    if host_is(&host, "studio.youtube.com") {
        return unsupported(
            &url,
            "youtube-audio-library",
            "YouTube Studio's Audio Library can't be imported by link. Download the track in YouTube Studio, then import the file.",
        );
    }
    if host_in(&host, &["youtube.com", "youtu.be", "youtube-nocookie.com"]) {
        let single = (host_is(&host, "youtu.be") && ctx.seg(0).is_some())
            || (ctx.seg_is(0, "watch") && ctx.query("v").is_some())
            || (["shorts", "live", "embed", "v"].iter().any(|p| ctx.seg_is(0, p)) && ctx.seg(1).is_some());
        if single {
            return class(&url, YtDlp, "youtube");
        }
        return unsupported(
            &url,
            "youtube",
            "This is a YouTube search, channel or playlist page. Open a single video or Short and import that URL.",
        );
    }
    if host_is(&host, "ads.tiktok.com") {
        return unsupported(
            &url,
            "tiktok-creative-center",
            "TikTok Creative Center is for trend research only. Open the sound or video on tiktok.com and import that URL.",
        );
    }
    if host_is(&host, "tiktok.com") {
        let short_link = (host_is(&host, "vm.tiktok.com") || host_is(&host, "vt.tiktok.com")) && ctx.seg(0).is_some();
        let video = ctx.seg(0).is_some_and(|s| s.starts_with('@'))
            && (ctx.seg_is(1, "video") || ctx.seg_is(1, "photo"))
            && ctx.seg(2).is_some();
        let other = ["music", "t", "embed", "v"].iter().any(|p| ctx.seg_is(0, p)) && ctx.seg(1).is_some();
        if short_link || video || other {
            return class(&url, YtDlp, "tiktok");
        }
        return unsupported(
            &url,
            "tiktok",
            "This is a TikTok profile, search or feed page. Open a single video (or its sound page) and import that URL.",
        );
    }
    if host_is(&host, "instagram.com") {
        if ["reel", "reels", "p", "tv"].iter().any(|p| ctx.seg_is(0, p)) && ctx.seg(1).is_some() {
            return class(&url, YtDlp, "instagram");
        }
        return unsupported(&url, "instagram", "This is an Instagram profile or feed page. Open a single Reel or post and import that URL.");
    }
    if host_in(&host, &["reddit.com", "redd.it"]) {
        let short = (host_is(&host, "redd.it")) && ctx.seg(0).is_some();
        let post = ctx.segs.iter().any(|s| s.eq_ignore_ascii_case("comments"))
            || (ctx.seg_is(0, "r") && ctx.seg_is(2, "s") && ctx.seg(3).is_some());
        if short || post {
            return class(&url, YtDlp, "reddit");
        }
        return unsupported(&url, "reddit", "This is a subreddit or listing page. Open a single post with a video and import that URL.");
    }
    if host_in(&host, &["x.com", "twitter.com"]) {
        let status = (ctx.seg_is(1, "status") || ctx.seg_is(1, "statuses")) && ctx.seg(2).is_some();
        if status {
            return class(&url, YtDlp, "x");
        }
        return unsupported(&url, "x", "This is an X profile or timeline. Open a single post with a video and import that URL.");
    }

    // ---- Valorant ----
    if host_in(&host, &["valorant.fandom.com", "static.wikia.nocookie.net"]) {
        if ctx.any_audio_ext().is_some() {
            let wiki = host_is(&host, "valorant.fandom.com") || ctx.seg_is(0, "valorant");
            return class(&url, Direct, if wiki { "valorant-wiki" } else { "url" });
        }
        return unsupported(
            &url,
            "valorant-wiki",
            "Wiki pages can't be imported directly. On the page, right-click the voice line's play/download link (static.wikia.nocookie.net/…/*.ogg), copy the link and import that.",
        );
    }
    if host_is(&host, "fandom.com") || host_is(&host, "wikia.nocookie.net") {
        if ctx.any_audio_ext().is_some() {
            return class(&url, Direct, "url");
        }
        return unsupported(&url, "url", "Wiki pages can't be imported directly. Copy the audio file's own link (…/*.ogg or *.mp3) and import that.");
    }
    if host_is(&host, "valorant-api.com") {
        if ctx.audio_ext().is_some() {
            return class(&url, Direct, "valorant-api");
        }
        return unsupported(&url, "valorant-api", "valorant-api.com provides agent metadata only; it has no voice-line audio.");
    }
    if host_is(&host, "sounds-resource.com") {
        if ctx.audio_ext().is_some() {
            return class(&url, Direct, "sounds-resource");
        }
        return unsupported(
            &url,
            "sounds-resource",
            "The Sounds Resource distributes ZIP archives. Download and extract it, then import the audio files from disk.",
        );
    }
    if host_in(&host, &["riotgames.com", "playvalorant.com"]) {
        let source = if host_is(&host, "developer.riotgames.com") { "riot-developer-portal" } else { "riot-legal" };
        return unsupported(&url, source, "Riot's sites are references only; Sounder doesn't download from them.");
    }

    // ---- SFX libraries ----
    if host_is(&host, "pixabay.com") {
        if ctx.audio_ext().is_some() {
            return class(&url, Direct, "pixabay");
        }
        return unsupported(
            &url,
            "pixabay",
            "Pixabay pages block automated downloads. Use the Download button on pixabay.com and import the file, or paste the direct cdn.pixabay.com audio link.",
        );
    }
    if host_is(&host, "zapsplat.com") {
        return unsupported(&url, "zapsplat", "Zapsplat needs a (free) account to download. Download the file on zapsplat.com, then import it from disk.");
    }
    if host_is(&host, "bbcrewind.co.uk") {
        return unsupported(
            &url,
            "bbc-sound-effects",
            "BBC Sound Effects are licensed for personal, educational or research use. Download the file on the site, then import it from disk.",
        );
    }
    if host_is(&host, "knowyourmeme.com") {
        return unsupported(
            &url,
            "knowyourmeme",
            "Know Your Meme is used for meme background only. Find the clip on YouTube, TikTok or Myinstants and import that URL.",
        );
    }

    // ---- anything else ----
    if ctx.audio_ext().is_some() {
        return class(&url, Direct, "url");
    }
    UrlClass { needs_probe: true, ..class(&url, YtDlp, "url") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_matching_is_suffix_safe() {
        assert!(host_is("www.youtube.com", "youtube.com"));
        assert!(host_is("youtube.com", "youtube.com"));
        assert!(!host_is("notyoutube.com", "youtube.com"));
        assert!(!host_is("youtube.com.evil.example", "youtube.com"));
    }

    #[test]
    fn parse_web_url_adds_scheme() {
        assert_eq!(parse_web_url("youtu.be/abc").unwrap().as_str(), "https://youtu.be/abc");
        assert!(parse_web_url("ftp://example.com/a.mp3").is_none());
        assert!(parse_web_url("file:///etc/passwd").is_none());
        assert!(parse_web_url("javascript:alert(1)").is_none());
        assert!(parse_web_url("").is_none());
        assert!(parse_web_url("two words").is_none());
        assert_eq!(parse_web_url(" https://a.example/x#frag ").unwrap().as_str(), "https://a.example/x");
    }
}
