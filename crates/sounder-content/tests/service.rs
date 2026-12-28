//! ContentService end to end against a local HTTP server: remote feed + kill-switch, cache
//! fallback, Valorant agents, direct downloads and the yt-dlp installer. No real network access.

mod common;

use std::sync::{Arc, Mutex};

use common::{Dirs, MP3_BYTES, Route, Server, closed_url, files_in, fixture, offline_endpoints, service};
use sha2::{Digest, Sha256};
use sounder_content::{ContentError, ContentService, Endpoints, ProgressFn, ToolPaths};
use sounder_model::{Facet, License, UrlImportMethod};

/// Tool paths that point at files that don't exist, so tests never pick up a yt-dlp/ffmpeg
/// installed on the developer machine for the configured slot.
fn no_tools() -> ToolPaths {
    ToolPaths::default()
}

/// One progress callback invocation: (fraction, message).
type ProgressUpdate = (Option<f32>, String);

fn source_enabled(svc: &ContentService, id: &str) -> Option<bool> {
    svc.source(id).map(|s| s.enabled)
}

#[tokio::test]
async fn bundled_feed_without_remote() {
    let dirs = Dirs::new();
    let svc = service(&dirs, None, offline_endpoints().await);
    let feed = svc.explore_feed(true).await;
    assert!(!feed.offline, "no remote configured is not offline");
    assert_eq!(feed.updated_at, "2026-12-28");
    assert_eq!(feed.sources, ContentService::bundled_sources());
    assert_eq!(feed.trending, ContentService::bundled_trending());
}

#[tokio::test]
async fn remote_feed_kill_switch_blocks_imports() {
    let server = Server::start(vec![("/feed.json", Route::json(fixture("remote_feed.json")))]).await;
    let dirs = Dirs::new();
    let svc = service(&dirs, Some(server.url("/feed.json")), offline_endpoints().await);

    let feed = svc.explore_feed(false).await;
    assert!(!feed.offline);
    assert_eq!(feed.updated_at, "2027-01-04");
    // Partial entry: everything but `enabled` comes from the bundled registry.
    let tiktok = feed.sources.iter().find(|s| s.id == "tiktok").unwrap();
    let bundled_tiktok = ContentService::bundled_sources().into_iter().find(|s| s.id == "tiktok").unwrap();
    assert!(!tiktok.enabled);
    assert_eq!(tiktok.name, bundled_tiktok.name);
    assert_eq!(tiktok.tos_url, bundled_tiktok.tos_url);
    let myinstants = feed.sources.iter().find(|s| s.id == "myinstants").unwrap();
    assert!(!myinstants.enabled);
    assert_eq!(myinstants.description, "Switched off remotely.");
    // New remote source; derived facet keys are dropped; the broken entry is skipped.
    let newsite = feed.sources.iter().find(|s| s.id == "newsite").unwrap();
    assert_eq!(newsite.default_tags.get(&Facet::Category), Some(&vec!["memes".to_string()]));
    assert!(!newsite.default_tags.contains_key(&Facet::Length));
    assert!(feed.sources.iter().all(|s| s.id != "broken-entry"));
    assert_eq!(feed.sources.len(), ContentService::bundled_sources().len() + 1);
    // The remote trending list replaces the bundled one; items of disabled sources are hidden.
    let ids: Vec<&str> = feed.trending.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["w01-newsite", "w01-youtube"]);

    // Kill-switch: inspection is blocked, downloads refuse — before any network access.
    let before = server.requests().len();
    let tools = no_tools();
    let insp = svc.inspect_url("https://www.tiktok.com/@someone/video/7300000000000000000", &tools).await;
    assert_eq!(insp.source_id, "tiktok");
    assert!(insp.blocked_reason.as_deref().is_some_and(|r| r.contains("kill-switch")), "{insp:?}");
    assert!(!insp.rights_notice.is_empty());
    let err = svc
        .download_url("https://www.myinstants.com/en/instant/vine-boom-sound-70972/", &tools, &dirs.downloads(), None)
        .await
        .unwrap_err();
    assert!(matches!(err, ContentError::SourceDisabled(ref n) if n == "Myinstants"), "{err:?}");
    assert_eq!(server.requests().len(), before);
    assert!(files_in(&dirs.downloads()).is_empty());

    // Still enabled sources aren't affected.
    let yt = svc.inspect_url("https://www.youtube.com/results?search_query=x", &tools).await;
    assert!(yt.blocked_reason.as_deref().is_some_and(|r| r.contains("single video")));
}

#[tokio::test]
async fn cached_remote_feed_keeps_the_kill_switch_offline() {
    let server = Server::start(vec![("/feed.yaml", Route::ok("text/yaml", fixture("remote_feed.yaml")))]).await;
    let feed_url = server.url("/feed.yaml");
    let dirs = Dirs::new();
    {
        let svc = service(&dirs, Some(feed_url.clone()), offline_endpoints().await);
        let feed = svc.explore_feed(true).await;
        assert!(!feed.offline);
        assert_eq!(feed.updated_at, "2027-01-11");
        assert_eq!(source_enabled(&svc, "youtube"), Some(false));
        // No remote trending list: the bundled one stays, minus disabled sources.
        assert!(!feed.trending.is_empty());
        assert!(feed.trending.iter().all(|t| t.source_id != "youtube" && t.source_id != "freesound"));
        let expected = ContentService::bundled_trending().iter().filter(|t| t.source_id != "youtube" && t.source_id != "freesound").count();
        assert_eq!(feed.trending.len(), expected);
        // Freesound is switched off too.
        assert!(matches!(svc.freesound_search("key", "boom", 1).await, Err(ContentError::SourceDisabled(n)) if n == "Freesound"));
        let fs = svc.source("freesound").unwrap();
        assert_eq!(fs.notes.as_deref(), Some("Paused while the API key is rotated."));
        assert_eq!(fs.mode, sounder_model::IntegrationMode::Api);
    }
    server.stop().await;

    // A new session: the cache applies immediately, and a failed refresh reports offline.
    let svc = service(&dirs, Some(feed_url.clone()), offline_endpoints().await);
    assert_eq!(source_enabled(&svc, "youtube"), Some(false), "cached kill-switch applies before any fetch");
    let feed = svc.explore_feed(true).await;
    assert!(feed.offline);
    assert_eq!(feed.updated_at, "2027-01-11");
    assert!(feed.trending.iter().all(|t| t.source_id != "youtube"));
    let err = svc.download_url("https://youtu.be/dQw4w9WgXcQ", &no_tools(), &dirs.downloads(), None).await.unwrap_err();
    assert!(matches!(err, ContentError::SourceDisabled(ref n) if n == "YouTube"), "{err:?}");

    // A cache written for another feed URL is ignored.
    let other = service(&dirs, Some(closed_url("/other.json").await), offline_endpoints().await);
    assert_eq!(source_enabled(&other, "youtube"), Some(true));
}

#[tokio::test]
async fn unreachable_feed_without_cache_falls_back_to_bundled() {
    let dirs = Dirs::new();
    let svc = service(&dirs, Some(closed_url("/feed.json").await), offline_endpoints().await);
    let feed = svc.explore_feed(false).await;
    assert!(feed.offline);
    assert_eq!(feed.trending, ContentService::bundled_trending());
    assert_eq!(feed.sources, ContentService::bundled_sources());
    // Within the retry back-off a non-refresh call doesn't fetch again but stays offline.
    assert!(svc.explore_feed(false).await.offline);
}

#[tokio::test]
async fn invalid_remote_feed_is_treated_as_unreachable() {
    let server = Server::start(vec![("/feed.json", Route::ok("text/html", "<html>maintenance</html>"))]).await;
    let dirs = Dirs::new();
    let svc = service(&dirs, Some(server.url("/feed.json")), offline_endpoints().await);
    let feed = svc.explore_feed(true).await;
    assert!(feed.offline);
    assert_eq!(feed.sources, ContentService::bundled_sources());
    assert!(!dirs.cache().join("feed.json").exists());
}

#[tokio::test]
async fn valorant_agents_from_api_cache_and_fallbacks() {
    let server = Server::start(vec![("/v1/agents", Route::json(fixture("valorant_api_agents.json")))]).await;
    let dirs = Dirs::new();
    let endpoints = Endpoints { valorant_agents: server.url("/v1/agents?isPlayableCharacter=true"), ..offline_endpoints().await };
    let svc = service(&dirs, None, endpoints.clone());

    assert_eq!(svc.valorant_agents(false).await, ContentService::bundled_agents());
    assert!(server.requests().is_empty(), "use_api = false never calls the API");

    let agents = svc.valorant_agents(true).await;
    let ids: Vec<&str> = agents.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["jett", "kay-o", "sova"]);
    assert!(agents.iter().all(|a| a.icon_url.as_deref().is_some_and(|u| u.starts_with("https://"))));
    let req = &server.requests()[0];
    assert_eq!(req.header("accept"), Some("application/json"));
    assert_eq!(req.header("user-agent"), Some("Sounder-tests/1.0"));

    // Cached for 24 h: no second request.
    assert_eq!(svc.valorant_agents(true).await, agents);
    assert_eq!(server.requests().len(), 1);
    server.stop().await;

    // Stale cache + unreachable API → the stale cache.
    let cache_file = dirs.cache().join("valorant-agents.json");
    let mut cached: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&cache_file).unwrap()).unwrap();
    cached["fetchedAtMs"] = serde_json::json!(0);
    std::fs::write(&cache_file, serde_json::to_vec(&cached).unwrap()).unwrap();
    let svc = service(&dirs, None, endpoints);
    assert_eq!(svc.valorant_agents(true).await, agents);

    // No usable cache + unreachable API → the bundled list.
    let fresh = Dirs::new();
    let svc = service(&fresh, None, offline_endpoints().await);
    assert_eq!(svc.valorant_agents(true).await, ContentService::bundled_agents());
}

#[tokio::test]
async fn valorant_api_kill_switch_uses_bundled_agents() {
    let server = Server::start(vec![
        ("/v1/agents", Route::json(fixture("valorant_api_agents.json"))),
        ("/feed.json", Route::json(r#"{"sources": [{"id": "valorant-api", "enabled": false}]}"#)),
    ])
    .await;
    let dirs = Dirs::new();
    let endpoints = Endpoints { valorant_agents: server.url("/v1/agents"), ..offline_endpoints().await };
    let svc = service(&dirs, Some(server.url("/feed.json")), endpoints);
    svc.explore_feed(true).await;
    assert_eq!(svc.valorant_agents(true).await, ContentService::bundled_agents());
    assert!(server.hits("/v1/agents").is_empty());
}

#[tokio::test]
async fn direct_download_saves_audio_with_progress() {
    let server = Server::start(vec![("/sounds/Vine_Boom.mp3", Route::ok("audio/mpeg", MP3_BYTES))]).await;
    let dirs = Dirs::new();
    let svc = service(&dirs, None, offline_endpoints().await);
    let url = server.url("/sounds/Vine_Boom.mp3");

    let insp = svc.inspect_url(&url, &no_tools()).await;
    assert_eq!((insp.method, insp.source_id.as_str(), insp.blocked_reason.as_deref()), (UrlImportMethod::Direct, "url", None));
    assert_eq!(insp.title.as_deref(), Some("Vine Boom"));
    assert!(server.requests().is_empty(), "inspecting a direct link doesn't download it");

    let seen: Arc<Mutex<Vec<ProgressUpdate>>> = Arc::default();
    let sink = seen.clone();
    let progress: ProgressFn = Box::new(move |f, m| sink.lock().unwrap().push((f, m.to_string())));
    let dl = svc.download_url(&url, &no_tools(), &dirs.downloads(), Some(progress)).await.unwrap();
    assert_eq!(dl.path, dirs.downloads().join("vine-boom.mp3"));
    assert_eq!(std::fs::read(&dl.path).unwrap(), MP3_BYTES);
    assert_eq!(dl.title.as_deref(), Some("Vine Boom"));
    assert_eq!((dl.source_id.as_str(), dl.source_url.as_str(), dl.license), ("url", url.as_str(), License::PersonalUse));
    assert_eq!(dl.attribution, None);
    assert!(dl.suggested_tags.get(&Facet::MemeType).is_some_and(|v| v.iter().any(|x| x == "reaction")), "{:?}", dl.suggested_tags);
    let last = seen.lock().unwrap().last().map(|(f, _)| *f);
    assert_eq!(last, Some(Some(1.0)));

    // A second import of the same name gets a new file.
    let again = svc.download_url(&url, &no_tools(), &dirs.downloads(), None).await.unwrap();
    assert_eq!(again.path, dirs.downloads().join("vine-boom-2.mp3"));
    assert_eq!(files_in(&dirs.downloads()), ["vine-boom-2.mp3", "vine-boom.mp3"]);
}

#[tokio::test]
async fn direct_download_rejects_pages_junk_and_oversized_files() {
    let server = Server::start(vec![
        ("/fake.mp3", Route::ok("text/html; charset=utf-8", "<!DOCTYPE html><html><body>Not here</body></html>")),
        ("/disguised.mp3", Route::ok("audio/mpeg", "<!doctype html><html><head><title>Login</title></head></html>")),
        ("/mystery.mp3", Route::ok("application/octet-stream", b"\x00\x01\x02\x03 definitely not audio \x04\x05".to_vec())),
        ("/empty.mp3", Route::ok("audio/mpeg", Vec::new())),
        ("/huge.mp3", Route::ok("audio/mpeg", MP3_BYTES).declared(60 * 1024 * 1024)),
        ("/gone.mp3", Route::status(404)),
        ("/error.mp3", Route::status(500)),
    ])
    .await;
    let dirs = Dirs::new();
    let svc = service(&dirs, None, offline_endpoints().await);
    let dest = dirs.downloads();
    let tools = no_tools();

    let expect_unsupported = |err: ContentError, needle: &str| match err {
        ContentError::Unsupported(m) => assert!(m.contains(needle), "{m:?} should mention {needle:?}"),
        other => panic!("expected Unsupported({needle}), got {other:?}"),
    };
    expect_unsupported(svc.download_url(&server.url("/fake.mp3"), &tools, &dest, None).await.unwrap_err(), "web page");
    expect_unsupported(svc.download_url(&server.url("/disguised.mp3"), &tools, &dest, None).await.unwrap_err(), "web page");
    expect_unsupported(svc.download_url(&server.url("/mystery.mp3"), &tools, &dest, None).await.unwrap_err(), "audio");
    expect_unsupported(svc.download_url(&server.url("/empty.mp3"), &tools, &dest, None).await.unwrap_err(), "empty");
    expect_unsupported(svc.download_url(&server.url("/huge.mp3"), &tools, &dest, None).await.unwrap_err(), "50 MB");
    expect_unsupported(svc.download_url(&server.url("/gone.mp3"), &tools, &dest, None).await.unwrap_err(), "404");
    let err = svc.download_url(&server.url("/error.mp3"), &tools, &dest, None).await.unwrap_err();
    assert!(matches!(err, ContentError::Network(ref m) if m.contains("500")), "{err:?}");

    assert!(files_in(&dest).is_empty(), "no partial files left: {:?}", files_in(&dest));
}

#[tokio::test]
async fn blocked_and_tool_dependent_links() {
    let dirs = Dirs::new();
    let svc = service(&dirs, None, offline_endpoints().await);
    let dest = dirs.downloads();
    let missing_tools = ToolPaths {
        ytdlp: Some(dirs.root.path().join("missing/yt-dlp")),
        ffmpeg: Some(dirs.root.path().join("missing/ffmpeg")),
        ..ToolPaths::default()
    };

    // Reference-only and search pages never download.
    let err = svc.download_url("https://knowyourmeme.com/memes/vine-boom", &missing_tools, &dest, None).await.unwrap_err();
    assert!(matches!(err, ContentError::Unsupported(_)), "{err:?}");
    let insp = svc.inspect_url("https://www.youtube.com/results?search_query=vine+boom", &missing_tools).await;
    assert_eq!(insp.method, UrlImportMethod::Unsupported);
    assert!(insp.blocked_reason.is_some());
    let insp = svc.inspect_url("not a link", &missing_tools).await;
    assert_eq!(insp.method, UrlImportMethod::Unsupported);
    assert!(insp.blocked_reason.is_some());

    // Freesound pages need the API.
    let err = svc.download_url("https://freesound.org/people/Benboncan/sounds/73581/", &missing_tools, &dest, None).await.unwrap_err();
    assert!(matches!(err, ContentError::ApiKeyRequired), "{err:?}");
    let insp = svc.inspect_url("https://freesound.org/people/Benboncan/sounds/73581/", &missing_tools).await;
    assert_eq!((insp.method, insp.source_id.as_str(), insp.blocked_reason.as_deref()), (UrlImportMethod::Freesound, "freesound", None));

    // Video links need yt-dlp; the notice and tags are still filled in.
    let insp = svc.inspect_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ", &missing_tools).await;
    assert_eq!(insp.method, UrlImportMethod::YtDlp);
    assert!(insp.rights_notice.contains("personal"), "{}", insp.rights_notice);
    if svc.tool_status(&missing_tools).await.ytdlp.path.is_none() {
        assert!(insp.blocked_reason.as_deref().is_some_and(|r| r.contains("yt-dlp")), "{insp:?}");
        let err = svc.download_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ", &missing_tools, &dest, None).await.unwrap_err();
        assert!(matches!(err, ContentError::ToolMissing(_)), "{err:?}");
    }
}

/// Every release asset name the installer may pick, so the test is platform independent.
const ASSET_NAMES: &[&str] =
    &["yt-dlp.exe", "yt-dlp_arm64.exe", "yt-dlp_x86.exe", "yt-dlp_macos", "yt-dlp_linux", "yt-dlp_linux_aarch64", "yt-dlp"];

fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn release_json(server: &Server) -> String {
    let mut assets: Vec<serde_json::Value> = ASSET_NAMES
        .iter()
        .map(|n| serde_json::json!({"name": n, "browser_download_url": server.url("/download/bin"), "size": 10}))
        .collect();
    assets.push(serde_json::json!({"name": "SHA2-256SUMS", "browser_download_url": server.url("/download/SHA2-256SUMS")}));
    serde_json::json!({"tag_name": "2026.12.20", "assets": assets}).to_string()
}

const FAKE_YTDLP: &[u8] = b"#!/bin/sh\necho 2026.12.20\n";

#[tokio::test]
async fn install_ytdlp_verifies_the_checksum() {
    let server = Server::start(vec![("/download/bin", Route::ok("application/octet-stream", FAKE_YTDLP))]).await;
    server.set("/release", Route::json(release_json(&server)));
    let dirs = Dirs::new();
    let endpoints = Endpoints { ytdlp_latest_release: server.url("/release"), ..offline_endpoints().await };
    let svc = service(&dirs, None, endpoints);

    // Wrong checksum: refused, nothing left behind.
    let wrong: String = ASSET_NAMES.iter().map(|n| format!("{}  {n}\n", "0".repeat(64))).collect();
    server.set("/download/SHA2-256SUMS", Route::ok("text/plain", wrong));
    let err = svc.install_ytdlp().await.unwrap_err();
    assert!(matches!(err, ContentError::ToolFailed(ref m) if m.contains("checksum")), "{err:?}");
    assert!(files_in(&dirs.tools()).is_empty(), "{:?}", files_in(&dirs.tools()));

    // Matching checksum: installed into tools_dir.
    let sums: String = ASSET_NAMES.iter().map(|n| format!("{}  {n}\n", hex_sha256(FAKE_YTDLP))).collect();
    server.set("/download/SHA2-256SUMS", Route::ok("text/plain", sums));
    let path = svc.install_ytdlp().await.unwrap();
    assert_eq!(path.parent(), Some(dirs.tools().as_path()));
    assert_eq!(std::fs::read(&path).unwrap(), FAKE_YTDLP);
    assert_eq!(files_in(&dirs.tools()).len(), 1);
    assert_eq!(server.requests()[0].header("accept"), Some("application/vnd.github+json"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o755);
        // The managed copy in tools_dir is found and runs.
        let status = svc.tool_status(&ToolPaths::default()).await;
        assert_eq!(status.ytdlp.path.as_deref(), Some(path.to_string_lossy().as_ref()));
        assert!(status.ytdlp.found);
        assert_eq!(status.ytdlp.version.as_deref(), Some("2026.12.20"));
    }

    // A release without any checksum is refused.
    server.set(
        "/release",
        Route::json(serde_json::json!({"assets": [{"name": ASSET_NAMES[0], "browser_download_url": server.url("/download/bin")}]}).to_string()),
    );
    let err = svc.install_ytdlp().await.unwrap_err();
    assert!(matches!(err, ContentError::ToolFailed(_)), "{err:?}");
}

#[tokio::test]
async fn install_ytdlp_reports_unreachable_releases() {
    let dirs = Dirs::new();
    let svc = service(&dirs, None, offline_endpoints().await);
    assert!(matches!(svc.install_ytdlp().await, Err(ContentError::ToolFailed(_))));
}

#[tokio::test]
async fn tool_status_with_configured_paths_that_dont_exist() {
    let dirs = Dirs::new();
    let svc = service(&dirs, None, offline_endpoints().await);
    let tools = ToolPaths {
        ytdlp: Some(dirs.root.path().join("nope/yt-dlp")),
        ffmpeg: Some(dirs.root.path().join("nope/ffmpeg")),
        whisper_cli: Some(dirs.root.path().join("nope/whisper-cli")),
        whisper_model: Some(dirs.root.path().join("nope/ggml-base.bin")),
    };
    let status = svc.tool_status(&tools).await;
    assert!(!status.whisper.found, "no whisper model, so whisper isn't usable");
    assert!(status.ytdlp.installable);
    let wav = dirs.root.path().join("clip.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    assert!(matches!(svc.transcribe(&wav, &tools).await, Err(ContentError::ToolMissing(_))));
}
