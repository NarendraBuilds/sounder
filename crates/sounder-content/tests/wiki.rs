//! Valorant Wiki voice lines end to end against a local HTTP server: listing (extraction, line
//! types, takes, allowlist, dedupe), the cache, the kill-switch, previews, downloads and the error
//! cases. The quotes page is a hand-made fixture for an invented agent; no real network access.

mod common;

use common::{Dirs, MP3_BYTES, Route, Server, files_in, fixture, offline_endpoints, service};
use sounder_content::{ContentError, ContentService, Endpoints};
use sounder_model::{AgentAbility, AgentVoiceLines, Facet, License, ValorantAgent};

fn breeze() -> ValorantAgent {
    ValorantAgent {
        id: "breeze".into(),
        name: "Breeze".into(),
        role: "duelist".into(),
        uuid: None,
        icon_url: None,
        abilities: vec![
            AgentAbility { slot: "Ability1".into(), name: "Tailwind Hop".into() },
            AgentAbility { slot: "Ultimate".into(), name: "Gale Force".into() },
        ],
    }
}

/// Audio files of the fixture (path under `/valorant/`).
const AUDIO_PATHS: &[&str] = &[
    "images/1/1a/BreezeSelect.mp3/revision/latest",
    "images/2/2b/BreezeHop1.mp3/revision/latest",
    "images/2/2c/BreezeHop2.mp3/revision/latest",
    "images/2/2d/BreezeHopQuiet.mp3/revision/latest",
    "images/4/4a/BreezeHopLand.ogg/revision/latest",
    "images/5/5a/BreezeUltAlly.mp3/revision/latest",
    "images/5/5b/BreezeUltEnemy.mp3/revision/latest",
    "images/6/6a/BreezeHeadshot.mp3/revision/latest",
    "images/7/7a/BreezePlant.mp3/revision/latest",
    "images/8/8b/BreezeToSageAlly.mp3/revision/latest",
    "images/8/8c/BreezeToSageEnemy.mp3/revision/latest",
    "images/8/8d/BreezeKillSage.mp3/revision/latest",
];

/// The fixture as an `action=parse` answer (formatversion 2) with the server's URLs filled in.
fn parse_answer(server: &Server, html_fixture: &str) -> String {
    let html = fixture(html_fixture).replace("{{AUDIO}}", &server.url("/valorant/")).replace("{{OTHER}}", &server.url("/othergame/"));
    serde_json::json!({
        "parse": {
            "title": "Breeze/Quotes",
            "pageid": 4242,
            "text": html,
            "sections": [
                {"toclevel": 1, "level": "2", "line": "Agent Selected", "anchor": "Agent_Selected"},
                {"toclevel": 1, "level": "2", "line": "Abilities", "anchor": "Abilities"},
                {"toclevel": 2, "level": "3", "line": "<i>Tailwind</i> Hop", "anchor": "Tailwind_Hop"},
                {"toclevel": 1, "level": "2", "line": "Agent-specific interactions", "anchor": "Agent-specific_interactions"}
            ]
        }
    })
    .to_string()
}

/// A wiki at `server`: the API answers with the fixture and every fixture file is served as MP3.
async fn wiki_server() -> Server {
    let server = Server::start(Vec::new()).await;
    server.set("/api.php", Route::json(parse_answer(&server, "wiki_quotes.html")));
    for path in AUDIO_PATHS {
        server.set(&format!("/valorant/{path}"), Route::ok("audio/mpeg", MP3_BYTES));
    }
    server.set("/othergame/images/3/3e/OtherGameLine.mp3/revision/latest", Route::ok("audio/mpeg", MP3_BYTES));
    server
}

async fn endpoints(server: &Server) -> Endpoints {
    Endpoints { valorant_wiki_api: server.url("/api.php"), valorant_wiki_audio: server.url("/valorant/"), ..offline_endpoints().await }
}

/// (id, name, transcript, section path, line type, take)
type Row<'a, S> = (&'a str, &'a str, Option<&'a str>, S, Option<&'a str>, Option<u32>);

async fn list(svc: &ContentService) -> AgentVoiceLines {
    svc.agent_voice_lines(&breeze(), false).await.unwrap_or_else(|e| panic!("list: {e}"))
}

#[tokio::test]
async fn quotes_page_is_listed_in_page_order() {
    let server = wiki_server().await;
    let dirs = Dirs::new();
    let svc = service(&dirs, None, endpoints(&server).await);
    let page = list(&svc).await;

    assert_eq!(page.agent_id, "breeze");
    assert_eq!(page.agent_name, "Breeze");
    assert_eq!(page.page_url, server.url("/wiki/Breeze/Quotes"));
    assert!(page.rights_notice.contains("Personal use only"), "{}", page.rights_notice);

    let got: Vec<Row<String>> = page
        .lines
        .iter()
        .map(|l| (l.id.as_str(), l.name.as_str(), l.transcript.as_deref(), l.section.join(" > "), l.line_type.as_deref(), l.take))
        .collect();
    let expected: Vec<Row<&str>> = vec![
        // Nested spans, entities, a footnote and the edit link are not part of the transcript.
        ("BreezeSelect.mp3", "Tailwinds are with us & rising.", Some("Tailwinds are with us & rising."), "Agent Selected", Some("select-lock-in"), None),
        // Two buttons before one transcript: takes of the same line. Heading text comes from the API.
        ("BreezeHop1.mp3", "*whooshes upward* (take 1)", Some("*whooshes upward*"), "Abilities > Tailwind Hop > Cast", Some("ability-callout"), Some(1)),
        ("BreezeHop2.mp3", "*whooshes upward* (take 2)", Some("*whooshes upward*"), "Abilities > Tailwind Hop > Cast", Some("ability-callout"), Some(2)),
        // No transcript: section + file title.
        ("BreezeHopQuiet.mp3", "Cast – Breeze Hop Quiet", None, "Abilities > Tailwind Hop > Cast", Some("ability-callout"), None),
        // The repeated BreezeSelect.mp3 and the file outside the allowed folder are skipped;
        // `src` works like `data-src`; the thumbnail's `data-src` is not a line.
        ("BreezeHopLand.ogg", "Feet back on the ground.", Some("Feet back on the ground."), "Abilities > Tailwind Hop > Cast", Some("ability-callout"), None),
        ("BreezeUltAlly.mp3", "Hold on to something, team!", Some("Hold on to something, team!"), "Abilities > Gale Force > Ally Cast", Some("ultimate"), None),
        ("BreezeUltEnemy.mp3", "A storm is coming your way.", Some("A storm is coming your way."), "Abilities > Gale Force > Enemy Cast", Some("ultimate-enemy"), None),
        // `div.mw-heading > h2` headings (newer markup).
        ("BreezeHeadshot.mp3", "Right between the clouds.", Some("Right between the clouds."), "Kill > Headshot", Some("kill"), None),
        ("BreezePlant.mp3", "Planted. Guard the gust.", Some("Planted. Guard the gust."), "Spike > Planted", Some("spike"), None),
        // Table cells; the nested translator's note is left out; inner quotes are kept.
        ("BreezeToSageAlly.mp3", "Patch me up later, healer.", Some("Patch me up later, healer."), "Agent-specific interactions", Some("agent-interaction"), None),
        (
            "BreezeToSageEnemy.mp3",
            r#""Your walls can't stop the wind." *laughs* "Not today.""#,
            Some(r#""Your walls can't stop the wind." *laughs* "Not today.""#),
            "Agent-specific interactions",
            Some("agent-interaction"),
            None,
        ),
        ("BreezeKillSage.mp3", "Blown away.", Some("Blown away."), "Agent-specific interactions", Some("agent-interaction"), None),
    ];
    let expected: Vec<_> = expected.into_iter().map(|(a, b, c, d, e, f)| (a, b, c, d.to_string(), e, f)).collect();
    assert_eq!(got, expected);

    let first = &page.lines[0];
    assert_eq!(first.audio_url, server.url("/valorant/images/1/1a/BreezeSelect.mp3/revision/latest"), "cache-buster dropped");
    assert_eq!(first.file_page_url.as_deref(), Some("https://valorant.fandom.com/wiki/File:BreezeSelect.mp3"));
    let ult = page.lines.iter().find(|l| l.id == "BreezeUltAlly.mp3").unwrap();
    assert_eq!(ult.file_page_url, Some(server.url("/wiki/File:BreezeUltAlly.mp3")), "relative file links are resolved");
    assert!(page.lines.iter().all(|l| l.clip_id.is_none()));
    assert!(page.lines.iter().all(|l| l.audio_url.starts_with(&server.url("/valorant/"))));

    // One parse request with a descriptive User-Agent; no audio was fetched.
    let hits = server.hits("/api.php");
    assert_eq!(hits.len(), 1);
    let query = hits[0].query();
    for (k, v) in [("action", "parse"), ("page", "Breeze/Quotes"), ("prop", "text|sections"), ("format", "json"), ("formatversion", "2")] {
        assert!(query.iter().any(|(qk, qv)| qk == k && qv == v), "{k}={v} missing from {query:?}");
    }
    assert_eq!(hits[0].header("user-agent"), Some("Sounder-tests/1.0"));
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn pages_are_cached_until_refreshed() {
    let server = wiki_server().await;
    let dirs = Dirs::new();
    let svc = service(&dirs, None, endpoints(&server).await);
    let a = list(&svc).await;
    let b = list(&svc).await;
    assert_eq!(a, b);
    // Previews and downloads use the cached page too.
    svc.voice_line_audio(&breeze(), "BreezeHop1.mp3").await.unwrap();
    assert_eq!(server.hits("/api.php").len(), 1);
    let c = svc.agent_voice_lines(&breeze(), true).await.unwrap();
    assert_eq!(c, a);
    assert_eq!(server.hits("/api.php").len(), 2);
}

#[tokio::test]
async fn kayo_uses_the_wiki_title_and_missing_pages_have_no_lines() {
    let server = Server::start(vec![(
        "/api.php",
        Route::json(r#"{"error":{"code":"missingtitle","info":"The page you specified doesn't exist.","*":"See /api.php"}}"#),
    )])
    .await;
    let dirs = Dirs::new();
    let svc = service(&dirs, None, endpoints(&server).await);
    let kayo = ContentService::bundled_agents().into_iter().find(|a| a.id == "kay-o").unwrap();
    let page = svc.agent_voice_lines(&kayo, false).await.unwrap();
    assert!(page.lines.is_empty());
    assert_eq!(page.agent_name, "KAY/O");
    assert_eq!(page.page_url, server.url("/wiki/KAYO/Quotes"));
    let query = server.hits("/api.php")[0].query();
    assert!(query.contains(&("page".to_string(), "KAYO/Quotes".to_string())), "{query:?}");

    // A page without any audio player (an agent whose lines aren't up yet) is empty too.
    server.set("/api.php", Route::json(r#"{"parse":{"title":"Breeze/Quotes","text":"<p>Lines coming soon.</p>","sections":[]}}"#));
    let page = svc.agent_voice_lines(&breeze(), false).await.unwrap();
    assert!(page.lines.is_empty());
}

#[tokio::test]
async fn kill_switch_blocks_listing_previews_and_downloads() {
    let server = wiki_server().await;
    let dirs = Dirs::new();
    let svc = service(&dirs, Some(server.url("/feed.json")), endpoints(&server).await);
    // Enabled (bundled registry): the page is listed and cached.
    assert!(!list(&svc).await.lines.is_empty());

    server.set("/feed.json", Route::json(r#"{"sources": [{"id": "valorant-wiki", "enabled": false}]}"#));
    let feed = svc.explore_feed(true).await;
    assert!(!feed.offline);
    assert_eq!(feed.sources.iter().find(|s| s.id == "valorant-wiki").map(|s| s.enabled), Some(false));

    let before = server.requests().len();
    let agent = breeze();
    let listed = svc.agent_voice_lines(&agent, false).await.unwrap_err();
    assert!(matches!(listed, ContentError::SourceDisabled(ref n) if n.contains("Valorant Wiki")), "{listed:?}");
    let refreshed = svc.agent_voice_lines(&agent, true).await.unwrap_err();
    assert!(matches!(refreshed, ContentError::SourceDisabled(_)), "{refreshed:?}");
    let preview = svc.voice_line_audio(&agent, "BreezeHop1.mp3").await.unwrap_err();
    assert!(matches!(preview, ContentError::SourceDisabled(_)), "{preview:?}");
    let download = svc.download_voice_line(&agent, "BreezeHop1.mp3", &dirs.downloads()).await.unwrap_err();
    assert!(matches!(download, ContentError::SourceDisabled(_)), "{download:?}");
    assert_eq!(server.requests().len(), before, "nothing is fetched while the source is off");
    assert!(files_in(&dirs.downloads()).is_empty());
}

#[tokio::test]
async fn preview_returns_the_audio_of_a_listed_line_only() {
    let server = wiki_server().await;
    let dirs = Dirs::new();
    let svc = service(&dirs, None, endpoints(&server).await);
    let agent = breeze();

    let bytes = svc.voice_line_audio(&agent, "BreezeHop1.mp3").await.unwrap();
    assert_eq!(bytes, MP3_BYTES);
    let hits = server.hits("/valorant/images/2/2b/BreezeHop1.mp3/revision/latest");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].target, "/valorant/images/2/2b/BreezeHop1.mp3/revision/latest");

    // Ids that aren't on the page (or were skipped) are refused without a request.
    let before = server.requests().len();
    for id in ["OtherGameLine.mp3", "Nope.mp3", "../api.php", ""] {
        let err = svc.voice_line_audio(&agent, id).await.unwrap_err();
        assert!(matches!(err, ContentError::Unsupported(_)), "{id}: {err:?}");
    }
    assert_eq!(server.requests().len(), before);
    assert!(server.hits("/othergame/images/3/3e/OtherGameLine.mp3/revision/latest").is_empty());

    // Something that isn't audio, a missing file, an oversized file.
    server.set("/valorant/images/2/2c/BreezeHop2.mp3/revision/latest", Route::ok("text/html", "<!doctype html><p>Not found</p>"));
    let err = svc.voice_line_audio(&agent, "BreezeHop2.mp3").await.unwrap_err();
    assert!(matches!(err, ContentError::Unsupported(_)), "{err:?}");
    server.set("/valorant/images/2/2c/BreezeHop2.mp3/revision/latest", Route::ok("application/octet-stream", b"just some bytes, not audio at all".to_vec()));
    let err = svc.voice_line_audio(&agent, "BreezeHop2.mp3").await.unwrap_err();
    assert!(matches!(err, ContentError::Unsupported(_)), "{err:?}");
    server.set("/valorant/images/2/2c/BreezeHop2.mp3/revision/latest", Route::status(404));
    let err = svc.voice_line_audio(&agent, "BreezeHop2.mp3").await.unwrap_err();
    assert!(matches!(err, ContentError::Unsupported(_)), "{err:?}");
    server.set("/valorant/images/2/2c/BreezeHop2.mp3/revision/latest", Route::ok("audio/mpeg", MP3_BYTES).declared(64 * 1024 * 1024));
    assert!(svc.voice_line_audio(&agent, "BreezeHop2.mp3").await.is_err());
}

#[tokio::test]
async fn download_carries_provenance_and_tags() {
    let server = wiki_server().await;
    let dirs = Dirs::new();
    let svc = service(&dirs, None, endpoints(&server).await);
    let agent = breeze();

    let (line, dl) = svc.download_voice_line(&agent, "BreezeUltAlly.mp3", &dirs.downloads()).await.unwrap();
    assert_eq!(line.id, "BreezeUltAlly.mp3");
    assert_eq!(line.line_type.as_deref(), Some("ultimate"));
    assert_eq!(std::fs::read(&dl.path).unwrap(), MP3_BYTES);
    assert_eq!(dl.path.extension().and_then(|e| e.to_str()), Some("mp3"));
    assert_eq!(files_in(&dirs.downloads()), vec!["breezeultally.mp3"]);
    assert_eq!(dl.title.as_deref(), Some("Hold on to something, team!"));
    assert_eq!(dl.source_id, "valorant-wiki");
    assert_eq!(dl.source_url, server.url("/valorant/images/5/5a/BreezeUltAlly.mp3/revision/latest"));
    assert_eq!(dl.license, License::PersonalUse);
    let attribution = dl.attribution.unwrap();
    assert!(attribution.starts_with("Breeze voice line. VALORANT © Riot Games. From the Valorant Wiki ("), "{attribution}");
    assert!(attribution.contains(&server.url("/wiki/File:BreezeUltAlly.mp3")), "{attribution}");
    let tag = |f: Facet| dl.suggested_tags.get(&f).cloned().unwrap_or_default();
    assert_eq!(tag(Facet::Category), ["valorant"]);
    assert_eq!(tag(Facet::Agent), ["breeze"]);
    assert_eq!(tag(Facet::Role), ["duelist"]);
    assert_eq!(tag(Facet::LineType), ["ultimate"]);
    assert_eq!(tag(Facet::Language), ["en"]);

    // A web page instead of audio leaves no file behind.
    server.set("/valorant/images/6/6a/BreezeHeadshot.mp3/revision/latest", Route::ok("text/html", "<html>blocked</html>"));
    let err = svc.download_voice_line(&agent, "BreezeHeadshot.mp3", &dirs.downloads()).await.unwrap_err();
    assert!(matches!(err, ContentError::Unsupported(_)), "{err:?}");
    assert_eq!(files_in(&dirs.downloads()), vec!["breezeultally.mp3"]);
}

#[tokio::test]
async fn changed_or_unreachable_wiki_is_an_error() {
    // Audio players but none under the allowed folder: the layout (or CDN) changed.
    let server = Server::start(Vec::new()).await;
    let html = format!(
        "<h2>Kill</h2><ul><li><audio data-src=\"{}\"></audio> \"Elsewhere.\"</li></ul>",
        server.url("/othergame/images/a/ab/X.mp3/revision/latest")
    );
    server.set("/api.php", Route::json(serde_json::json!({"parse": {"text": html, "sections": []}}).to_string()));
    let dirs = Dirs::new();
    let svc = service(&dirs, None, endpoints(&server).await);
    let err = svc.agent_voice_lines(&breeze(), false).await.unwrap_err();
    assert!(matches!(err, ContentError::Parse(ref m) if m.contains("audio players")), "{err:?}");

    // Not JSON (a captcha or error page).
    server.set("/api.php", Route::ok("text/html", "<!doctype html><title>Please wait</title>"));
    assert!(matches!(svc.agent_voice_lines(&breeze(), false).await, Err(ContentError::Parse(_))));

    // Server errors and no connection.
    server.set("/api.php", Route::status(500));
    assert!(matches!(svc.agent_voice_lines(&breeze(), false).await, Err(ContentError::Network(_))));
    let offline = service(&Dirs::new(), None, offline_endpoints().await);
    assert!(matches!(offline.agent_voice_lines(&breeze(), false).await, Err(ContentError::Network(_))));
    // Errors aren't cached: the next call succeeds once the wiki is back.
    server.set("/api.php", Route::json(parse_answer(&server, "wiki_quotes.html")));
    assert_eq!(svc.agent_voice_lines(&breeze(), false).await.unwrap().lines.len(), 12);
}
