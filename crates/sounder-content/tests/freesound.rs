//! Freesound: response parsing (fixtures) and the API client against a local server.

mod common;

use common::{Dirs, MP3_BYTES, Route, Server, fixture, offline_endpoints, service};
use sounder_content::freesound::{PAGE_SIZE, parse_search_page, parse_sound};
use sounder_content::{ContentError, Endpoints};
use sounder_model::{Facet, License};

#[test]
fn search_fixture_maps_licenses_and_skips_hits_without_previews() {
    let page = parse_search_page(&fixture("freesound_search.json"), 1).unwrap();
    assert_eq!((page.count, page.page), (137, 1));
    let ids: Vec<u64> = page.hits.iter().map(|h| h.id).collect();
    assert_eq!(ids, [73581, 204567, 31415, 99001, 1200], "the hit without a preview is skipped");

    let licenses: Vec<License> = page.hits.iter().map(|h| h.license).collect();
    assert_eq!(licenses, [License::CcBy, License::Cc0, License::CcBy, License::CcByNc, License::Unknown]);

    let trombone = &page.hits[0];
    assert_eq!(trombone.attribution, "\"Sad Trombone.wav\" by Benboncan (https://freesound.org/s/73581/) — CC BY");
    assert_eq!(trombone.license_url, "https://creativecommons.org/licenses/by/");
    assert_eq!(trombone.preview_url, "https://cdn.freesound.org/previews/73/73581_634166-hq.mp3");
    assert_eq!(trombone.page_url, "https://freesound.org/people/Benboncan/sounds/73581/");
    assert_eq!(trombone.tags, ["trombone", "sad", "fail", "wah"]);
    assert!((trombone.duration_s - 3.917).abs() < 1e-4);

    let whoosh = &page.hits[1];
    assert_eq!(whoosh.attribution, "\"Whoosh fast\" by fx_maker (https://freesound.org/s/204567/) — CC0 1.0");
    assert_eq!(whoosh.license_url, "https://creativecommons.org/publicdomain/zero/1.0/");

    // Legacy deed URL, LQ preview fallback, trimmed username.
    let crowd = &page.hits[2];
    assert_eq!(crowd.username, "oldtimer");
    assert_eq!(crowd.attribution, "\"crowd cheer short\" by oldtimer (https://freesound.org/s/31415/) — CC BY 3.0");
    assert_eq!(crowd.license_url, "https://creativecommons.org/licenses/by/3.0/");
    assert_eq!(crowd.preview_url, "https://cdn.freesound.org/previews/31/31415_2718-lq.mp3");

    assert_eq!(page.hits[3].attribution, "\"ding ding\" by nc_person (https://freesound.org/s/99001/) — CC BY-NC");

    // Sampling+ isn't a license Sounder can classify; empty names get a placeholder; page URL fallback.
    let sampled = &page.hits[4];
    assert_eq!(sampled.name, "Freesound #1200");
    assert_eq!(sampled.page_url, "https://freesound.org/s/1200/");
    assert_eq!(sampled.attribution, "\"Freesound #1200\" by sampler (https://freesound.org/s/1200/) — Sampling+");
}

#[test]
fn malformed_responses_are_parse_errors() {
    assert!(matches!(parse_search_page("<html>", 1), Err(ContentError::Parse(_))));
    assert!(matches!(parse_search_page("{\"count\": 3}", 1), Err(ContentError::Parse(_))));
    assert!(matches!(parse_sound("{\"id\": 1, \"previews\": {}}"), Err(ContentError::Parse(_))));
    let sound = parse_sound(&fixture("freesound_sound.json")).unwrap();
    assert_eq!((sound.id, sound.license), (73581, License::CcBy));
}

async fn api_service(dirs: &Dirs, server: &Server) -> sounder_content::ContentService {
    let endpoints = Endpoints { freesound_api: server.url("/apiv2"), ..offline_endpoints().await };
    service(dirs, None, endpoints)
}

#[tokio::test]
async fn search_sends_token_filter_and_paging() {
    let server = Server::start(vec![("/apiv2/search/", Route::json(fixture("freesound_search.json")))]).await;
    let dirs = Dirs::new();
    let svc = api_service(&dirs, &server).await;

    let page = svc.freesound_search(" my-key ", "sad trombone", 2).await.unwrap();
    assert_eq!((page.page, page.hits.len()), (2, 5));
    let reqs = server.hits("/apiv2/search/");
    assert_eq!(reqs.len(), 1);
    let req = &reqs[0];
    assert_eq!(req.header("authorization"), Some("Token my-key"));
    let q = req.query();
    let get = |k: &str| q.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    assert_eq!(get("query"), Some("sad trombone"));
    assert_eq!(get("filter"), Some("duration:[0 TO 30]"));
    assert_eq!(get("page"), Some("2"));
    assert_eq!(get("page_size"), Some(PAGE_SIZE.to_string().as_str()));
    assert!(get("fields").is_some_and(|f| f.contains("previews") && f.contains("license")));
}

#[tokio::test]
async fn search_falls_back_to_the_legacy_endpoint() {
    let server = Server::start(vec![("/apiv2/search/text/", Route::json(fixture("freesound_search.json")))]).await;
    let dirs = Dirs::new();
    let svc = api_service(&dirs, &server).await;
    let page = svc.freesound_search("key", "whoosh", 1).await.unwrap();
    assert_eq!(page.hits.len(), 5);
    assert_eq!(server.hits("/apiv2/search/").len(), 1);
    assert_eq!(server.hits("/apiv2/search/text/").len(), 1);
    // Past the last page both endpoints answer 404: an empty page, not an error.
    server.set("/apiv2/search/text/", Route::status(404));
    let empty = svc.freesound_search("key", "whoosh", 9).await.unwrap();
    assert_eq!((empty.page, empty.hits.len()), (9, 0));
}

#[tokio::test]
async fn key_problems_map_to_api_key_required() {
    let server = Server::start(vec![("/apiv2/search/", Route::status(401)), ("/apiv2/sounds/5/", Route::status(403))]).await;
    let dirs = Dirs::new();
    let svc = api_service(&dirs, &server).await;
    assert!(matches!(svc.freesound_search("   ", "x", 1).await, Err(ContentError::ApiKeyRequired)));
    assert!(server.requests().is_empty(), "no request without a key");
    assert!(matches!(svc.freesound_search("bad", "x", 1).await, Err(ContentError::ApiKeyRequired)));
    assert!(matches!(svc.freesound_download("bad", 5, &dirs.downloads()).await, Err(ContentError::ApiKeyRequired)));
    server.set("/apiv2/search/", Route::status(429));
    assert!(matches!(svc.freesound_search("key", "x", 1).await, Err(ContentError::Network(m)) if m.contains("rate limit")));
}

#[tokio::test]
async fn download_fetches_the_preview_with_license_and_attribution() {
    let server = Server::start(vec![]).await;
    let sound = fixture("freesound_sound.json").replace("https://cdn.freesound.org", &server.url("/cdn"));
    server.set("/apiv2/sounds/73581/", Route::json(sound));
    server.set("/cdn/previews/73/73581_634166-hq.mp3", Route::ok("audio/mpeg", MP3_BYTES));
    let dirs = Dirs::new();
    let svc = api_service(&dirs, &server).await;

    let dl = svc.freesound_download("key", 73581, &dirs.downloads()).await.unwrap();
    assert_eq!(dl.path.parent(), Some(dirs.downloads().as_path()));
    assert_eq!(dl.path.file_name().unwrap(), "freesound-73581.mp3");
    assert_eq!(std::fs::read(&dl.path).unwrap(), MP3_BYTES);
    assert_eq!(dl.title.as_deref(), Some("Sad Trombone.wav"));
    assert_eq!(dl.source_id, "freesound");
    assert_eq!(dl.source_url, "https://freesound.org/people/Benboncan/sounds/73581/");
    assert_eq!(dl.license, License::CcBy);
    assert_eq!(dl.attribution.as_deref(), Some("\"Sad Trombone.wav\" by Benboncan (https://freesound.org/s/73581/) — CC BY"));
    assert_eq!(dl.suggested_tags.get(&Facet::Category).map(Vec::as_slice), Some(&["sfx".to_string()][..]));
    assert!(dl.suggested_tags.keys().all(|f| !f.is_derived()));

    // The API token never goes to the preview CDN.
    let preview = server.hits("/cdn/previews/73/73581_634166-hq.mp3");
    assert_eq!(preview.len(), 1);
    assert_eq!(preview[0].header("authorization"), None);
    assert_eq!(server.hits("/apiv2/sounds/73581/")[0].header("authorization"), Some("Token key"));
}

#[tokio::test]
async fn missing_sound_is_unsupported() {
    let server = Server::start(vec![]).await;
    let dirs = Dirs::new();
    let svc = api_service(&dirs, &server).await;
    let err = svc.freesound_download("key", 42, &dirs.downloads()).await.unwrap_err();
    assert!(matches!(err, ContentError::Unsupported(ref m) if m.contains("42")), "{err:?}");
    assert!(common::files_in(&dirs.downloads()).is_empty());
}
