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
    assert!(jett.abilities.iter().any(|a| a.slot.eq_ignore_ascii_case("ultimate")), "{:?}", jett.abilities);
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

#[tokio::test]
#[ignore = "network"]
async fn valorant_wiki_voice_lines_for_jett_kayo_reyna_and_killjoy() {
    let dirs = Dirs::new();
    let svc = live_service(&dirs);
    let agents = ContentService::bundled_agents();
    for (i, id) in ["jett", "kay-o", "reyna"].into_iter().enumerate() {
        if i > 0 {
            // Be gentle with the wiki (≤ 1 request per second).
            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        }
        let agent = agents.iter().find(|a| a.id == id).expect("bundled agent");
        let page = svc.agent_voice_lines(agent, false).await.unwrap_or_else(|e| panic!("{id}: {e}"));
        let lines = &page.lines;
        let with_type = |t: &str| lines.iter().filter(|l| l.line_type.as_deref() == Some(t)).count();
        let transcribed = lines.iter().filter(|l| l.transcript.is_some()).count();
        eprintln!(
            "{id}: {} lines, {transcribed} with transcripts, select {}, ultimate {}, ultimate-enemy {}, ability {}, kill {}, interactions {}",
            lines.len(),
            with_type("select-lock-in"),
            with_type("ultimate"),
            with_type("ultimate-enemy"),
            with_type("ability-callout"),
            with_type("kill"),
            with_type("agent-interaction")
        );
        assert!(lines.len() > 300, "{id}: only {} lines", lines.len());
        assert!(with_type("select-lock-in") > 0, "{id}: no agent-select lines");
        assert!(with_type("ultimate") > 0, "{id}: no ultimate lines");
        assert!(transcribed * 10 >= lines.len() * 8, "{id}: {transcribed}/{} transcribed", lines.len());
        assert!(lines.iter().all(|l| l.audio_url.starts_with("https://static.wikia.nocookie.net/valorant/")));
        let mut urls: Vec<&str> = lines.iter().map(|l| l.audio_url.as_str()).collect();
        urls.sort_unstable();
        urls.dedup();
        assert_eq!(urls.len(), lines.len(), "{id}: every file once");
        if id == "kay-o" {
            // NULL/cmd's "Enemy Downed"/"Enemy Rebooted" lines are heard by the enemy team.
            assert!(with_type("ultimate-enemy") > 1, "kay-o: {} ultimate-enemy lines", with_type("ultimate-enemy"));
        }
    }
    // Killjoy's Pings section is titled "Killjoy": its ping lines are flagged misleading.
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let killjoy = agents.iter().find(|a| a.id == "killjoy").expect("killjoy");
    let page = svc.agent_voice_lines(killjoy, false).await.unwrap_or_else(|e| panic!("killjoy: {e}"));
    let flagged: Vec<&str> = page.lines.iter().filter(|l| sounder_content::voice_line_misleading(killjoy, l)).map(|l| l.id.as_str()).collect();
    let pings: Vec<&str> = page.lines.iter().filter(|l| l.section.first().is_some_and(|s| s == "Killjoy")).map(|l| l.id.as_str()).collect();
    eprintln!("killjoy: {} lines, {} misleading, {} under \"Killjoy\": {pings:?}", page.lines.len(), flagged.len(), pings.len());
    assert!(pings.contains(&"KilljoyPing1.mp3") && pings.len() < 40, "{pings:?}");
    assert!(pings.iter().all(|id| flagged.contains(id)), "{flagged:?}");
    // One preview: the CDN serves the URL without its cache-buster as audio.
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let jett = agents.iter().find(|a| a.id == "jett").expect("jett");
    let page = svc.agent_voice_lines(jett, false).await.expect("cached page");
    let pick = page.lines.iter().find(|l| l.line_type.as_deref() == Some("select-lock-in")).expect("select line");
    let bytes = svc.voice_line_audio(jett, &pick.id).await.unwrap_or_else(|e| panic!("preview {}: {e}", pick.audio_url));
    assert!(bytes.len() > 1000, "{} bytes", bytes.len());
}
