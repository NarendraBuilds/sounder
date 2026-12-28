//! Live checks against the real services. All `#[ignore]` (network): run with
//! `cargo test -p sounder-content --test live -- --ignored`.
//! Set `FREESOUND_API_KEY` to include the Freesound checks.

mod common;

use common::Dirs;
use sounder_content::{ContentConfig, ContentService};

fn live_service(dirs: &Dirs) -> ContentService {
    ContentService::new(ContentConfig {
        cache_dir: dirs.cache(),
        tools_dir: dirs.tools(),
        remote_feed_url: None,
        user_agent: "Sounder-live-tests/1.0".into(),
    })
    .expect("service")
}

#[tokio::test]
#[ignore = "network"]
async fn valorant_api_agents_are_playable_and_have_icons() {
    let dirs = Dirs::new();
    let svc = live_service(&dirs);
    let agents = svc.valorant_agents(true).await;
    assert!(agents.len() >= 25, "got {} agents", agents.len());
    assert!(dirs.cache().join("valorant-agents.json").exists(), "the API answer was cached");
    let jett = agents.iter().find(|a| a.id == "jett").expect("jett");
    assert_eq!(jett.role, "duelist");
    assert!(jett.icon_url.as_deref().is_some_and(|u| u.starts_with("https://")));
    assert!(jett.abilities.iter().any(|a| a.slot == "ultimate"));
}

#[tokio::test]
#[ignore = "network; needs FREESOUND_API_KEY"]
async fn freesound_search_and_download() {
    let Ok(key) = std::env::var("FREESOUND_API_KEY") else {
        eprintln!("FREESOUND_API_KEY not set; skipping");
        return;
    };
    let dirs = Dirs::new();
    let svc = live_service(&dirs);
    let page = svc.freesound_search(&key, "sad trombone", 1).await.expect("search");
    assert!(page.count > 0 && !page.hits.is_empty());
    assert!(page.hits.iter().all(|h| h.duration_s <= 30.5 && !h.attribution.is_empty()));
    let first = &page.hits[0];
    let dl = svc.freesound_download(&key, first.id, &dirs.downloads()).await.expect("download");
    assert!(std::fs::metadata(&dl.path).expect("file").len() > 0);
    assert_eq!(dl.license, first.license);
}

#[tokio::test]
#[ignore = "network"]
async fn myinstants_instant_page_downloads() {
    let dirs = Dirs::new();
    let svc = live_service(&dirs);
    let url = "https://www.myinstants.com/en/instant/vine-boom-sound-70972/";
    let insp = svc.inspect_url(url, &Default::default()).await;
    assert_eq!(insp.blocked_reason, None, "{insp:?}");
    let dl = svc.download_url(url, &Default::default(), &dirs.downloads(), None).await.expect("download");
    assert!(std::fs::metadata(&dl.path).expect("file").len() > 1000);
    assert_eq!(dl.source_id, "myinstants");
}
