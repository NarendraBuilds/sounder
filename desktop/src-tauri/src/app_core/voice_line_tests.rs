//! Valorant Wiki voice lines through the core, against a local HTTP server that serves an
//! invented quotes page and a generated WAV: listing with library state, import with tags and
//! provenance, duplicate skips, two downloads at a time, cancellation and the error messages.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use sounder_content::{ContentConfig, ContentService, Endpoints};
use sounder_engine::{Engine, EngineConfig};
use sounder_library::Library;
use sounder_model::{
    Facet, IntegrationSettings, License, Settings, VoiceLineImportSummary, VoiceLineProgress, VoiceLineStatus,
};
use tokio::runtime::Handle;

use super::voice_lines::{WIKI_CHANGED, WIKI_DISABLED, WIKI_OFFLINE};
use super::{AppCore, CoreError, CoreParts};
use crate::events::EV_VOICE_LINE_IMPORT;
use crate::events::tests::RecordingSink;
use crate::hotkeys::HotkeyService;
use crate::hotkeys::registrar::Registrar;
use crate::hotkeys::registrar::tests::FakeBackend;
use crate::platform::tests::FakePlatform;

/// Line ids of the invented page, in order.
const LINES: [&str; 4] = ["InventedSelect.wav", "InventedKill.wav", "InventedKill2.wav", "InventedKill3.wav"];
/// The page's last line, under Spike → Planted.
const SPIKE_LINE: &str = "InventedSpikePlanted.wav";

/// A half-second 16-bit mono 440 Hz tone as a WAV file.
fn tone_wav() -> Vec<u8> {
    let rate = 48_000u32;
    let samples: Vec<i16> =
        (0..rate / 2).map(|i| ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 12_000.0) as i16).collect();
    let data_len = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data_len as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    for v in [16u32.to_le_bytes().as_slice(), &1u16.to_le_bytes(), &1u16.to_le_bytes(), &rate.to_le_bytes()] {
        bytes.extend_from_slice(v);
    }
    for v in [(rate * 2).to_le_bytes().as_slice(), &2u16.to_le_bytes(), &16u16.to_le_bytes(), b"data", &data_len.to_le_bytes()] {
        bytes.extend_from_slice(v);
    }
    for s in samples {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    bytes
}

fn button(audio_base: &str, file: &str) -> String {
    format!(
        r#"<span class="audio-button"><audio data-src="{audio_base}images/a/ab/{file}/revision/latest?cb=7"><a href="/wiki/File:{file}">File</a></audio></span>"#
    )
}

/// The invented quotes page as an `action=parse` answer.
fn quotes_answer(audio_base: &str) -> String {
    let html = format!(
        "<h2><span class=\"mw-headline\" id=\"Agent_Selected\">Agent Selected</span></h2><ul><li>{} \"An invented select line.\"</li></ul>\
         <h2><span class=\"mw-headline\" id=\"Kill\">Kill</span></h2><ul>\
         <li>{} \"Sage, this invented kill line names another agent.\"</li>\
         <li>{} \"A second invented kill line.\"</li><li>{} \"A third invented kill line.\"</li></ul>\
         <h2><span class=\"mw-headline\" id=\"Spike\">Spike</span></h2><h3><span class=\"mw-headline\" id=\"Planted\">Planted</span></h3>\
         <ul><li>{} \"An invented spike line.\"</li></ul>",
        button(audio_base, LINES[0]),
        button(audio_base, LINES[1]),
        button(audio_base, LINES[2]),
        button(audio_base, LINES[3]),
        button(audio_base, SPIKE_LINE),
    );
    serde_json::json!({"parse": {"title": "Jett/Quotes", "text": html, "sections": []}}).to_string()
}

/// Holds audio responses while closed.
#[derive(Default)]
struct Gate {
    closed: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn set_closed(&self, closed: bool) {
        *self.closed.lock() = closed;
        self.changed.notify_all();
    }

    fn wait_open(&self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut closed = self.closed.lock();
        while *closed && Instant::now() < deadline {
            self.changed.wait_for(&mut closed, Duration::from_millis(50));
        }
    }
}

/// Extra routes: path → (content type, body).
type Routes = Mutex<HashMap<String, (String, Vec<u8>)>>;

/// A tiny HTTP server: `/api.php` → the quotes page, `/valorant/…` → the tone, `/feed.json` →
/// whatever was set; everything else 404.
struct WikiServer {
    base: String,
    /// Request paths, in arrival order.
    hits: Arc<Mutex<Vec<String>>>,
    routes: Arc<Routes>,
    gate: Arc<Gate>,
    active: Arc<AtomicUsize>,
    max_active: Arc<AtomicUsize>,
}

impl WikiServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| panic!("{e}"));
        let base = format!("http://{}", listener.local_addr().unwrap_or_else(|e| panic!("{e}")));
        let server = WikiServer {
            base: base.clone(),
            hits: Arc::default(),
            routes: Arc::default(),
            gate: Arc::default(),
            active: Arc::default(),
            max_active: Arc::default(),
        };
        server.set("/api.php", "application/json", quotes_answer(&format!("{base}/valorant/")).into_bytes());
        let (hits, routes, gate, active, max_active) =
            (server.hits.clone(), server.routes.clone(), server.gate.clone(), server.active.clone(), server.max_active.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (hits, routes, gate, active, max_active) = (hits.clone(), routes.clone(), gate.clone(), active.clone(), max_active.clone());
                std::thread::spawn(move || serve(stream, &hits, &routes, &gate, &active, &max_active));
            }
        });
        server
    }

    fn set(&self, path: &str, content_type: &str, body: Vec<u8>) {
        self.routes.lock().insert(path.to_string(), (content_type.to_string(), body));
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    fn audio_hits(&self) -> usize {
        self.hits.lock().iter().filter(|p| p.starts_with("/valorant/")).count()
    }

    fn endpoints(&self) -> Endpoints {
        Endpoints {
            valorant_agents: self.url("/v1/agents"),
            freesound_api: self.url("/apiv2"),
            ytdlp_latest_release: self.url("/release"),
            valorant_wiki_api: self.url("/api.php"),
            valorant_wiki_audio: self.url("/valorant/"),
        }
    }
}

fn serve(
    mut stream: TcpStream,
    hits: &Mutex<Vec<String>>,
    routes: &Routes,
    gate: &Gate,
    active: &AtomicUsize,
    max_active: &AtomicUsize,
) {
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => head.extend_from_slice(&buf[..n]),
        }
    }
    let head = String::from_utf8_lossy(&head);
    let target = head.split(' ').nth(1).unwrap_or("/");
    let path = target.split('?').next().unwrap_or("/").to_string();
    hits.lock().push(path.clone());
    let (status, content_type, body) = if path.starts_with("/valorant/") {
        let now = active.fetch_add(1, Ordering::SeqCst) + 1;
        max_active.fetch_max(now, Ordering::SeqCst);
        gate.wait_open();
        active.fetch_sub(1, Ordering::SeqCst);
        ("200 OK", "audio/wav".to_string(), tone_wav())
    } else {
        match routes.lock().get(&path).cloned() {
            Some((ct, body)) => ("200 OK", ct, body),
            None => ("404 Not Found", "text/plain".to_string(), b"not found".to_vec()),
        }
    };
    let header = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(&body);
}

struct Fixture {
    core: Arc<AppCore>,
    sink: Arc<RecordingSink>,
    _dir: tempfile::TempDir,
}

fn fixture(endpoints: Endpoints, remote_feed_url: Option<String>) -> Fixture {
    let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let library = Library::open(dir.path()).unwrap_or_else(|e| panic!("{e}"));
    let platform = Arc::new(FakePlatform::default());
    let rt = Handle::current();
    let hotkeys = HotkeyService::new(platform.clone(), rt.clone(), false);
    hotkeys.set_registrar(Registrar::spawn(Box::new(FakeBackend::default())).unwrap_or_else(|e| panic!("{e}")));
    let sink = Arc::new(RecordingSink::default());
    let config = ContentConfig { remote_feed_url, ..crate::setup::content_config(dir.path()) };
    let content = ContentService::new(config).map(|c| Arc::new(c.with_endpoints(endpoints))).map_err(|e| e.to_string());
    // Bundled agents only: no valorant-api.com.
    let settings = Settings {
        integrations: IntegrationSettings { valorant_api_enabled: false, ..Default::default() },
        ..Default::default()
    };
    let core = AppCore::new(CoreParts {
        engine: Engine::new(EngineConfig::default()),
        library,
        content,
        data_dir: dir.path().to_path_buf(),
        sink: sink.clone(),
        platform,
        hotkeys,
        rt,
        app_version: "0.0.0-test".into(),
        settings,
    });
    Fixture { core, sink, _dir: dir }
}

fn progress_events(f: &Fixture) -> Vec<VoiceLineProgress> {
    f.sink
        .named(EV_VOICE_LINE_IMPORT)
        .into_iter()
        .map(|v| serde_json::from_value(v).unwrap_or_else(|e| panic!("{e}")))
        .collect()
}

async fn import(f: &Fixture, ids: &[&str]) -> VoiceLineImportSummary {
    f.core.import_voice_lines("jett", ids.iter().map(|s| s.to_string()).collect()).await.unwrap_or_else(|e| panic!("{e}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lines_are_imported_with_tags_and_skipped_once_in_the_library() {
    let server = WikiServer::start();
    let f = fixture(server.endpoints(), None);

    let page = f.core.agent_voice_lines("jett", false).await.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(page.agent_name, "Jett");
    assert_eq!(page.lines.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), [&LINES[..], &[SPIKE_LINE]].concat());
    assert!(page.lines.iter().all(|l| l.clip_id.is_none()));
    assert!(page.rights_notice.contains("Personal use only"));

    // Preview: the bytes come through the core (the webview never sees the wiki URL's response).
    let bytes = f.core.voice_line_audio("jett", LINES[1]).await.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(bytes, tone_wav());

    let changes = Arc::new(AtomicUsize::new(0));
    let counter = changes.clone();
    f.core.library().on_change(Box::new(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let summary = import(&f, &[LINES[1]]).await;
    assert_eq!((summary.imported, summary.skipped, summary.failed, summary.cancelled), (1, 0, 0, false));
    assert_eq!(changes.load(Ordering::SeqCst), 1, "one library write per line");
    let result = &summary.results[0];
    assert_eq!((result.line_id.as_str(), result.status), (LINES[1], VoiceLineStatus::Imported));
    let clip_id = result.clip_id.clone().unwrap_or_default();
    let clip = f.core.library().get_clip(&clip_id).unwrap_or_else(|e| panic!("{e}")).unwrap_or_else(|| panic!("clip"));
    assert_eq!(clip.name, "Sage, this invented kill line names another agent.");
    assert_eq!(clip.transcript.as_deref(), Some("Sage, this invented kill line names another agent."));
    let tags = |facet: Facet| clip.tags.get(&facet).cloned().unwrap_or_default();
    assert_eq!(tags(Facet::Category), ["valorant"]);
    assert_eq!(tags(Facet::Agent), ["jett"], "the other agent named in the line is not tagged");
    assert_eq!(tags(Facet::Role), ["duelist"]);
    assert_eq!(tags(Facet::LineType), ["kill"]);
    assert_eq!(tags(Facet::Language), ["en"]);
    assert!(!clip.misleading, "a kill line isn't a game callout");
    let provenance = clip.provenance.clone().unwrap_or_else(|| panic!("provenance"));
    assert_eq!(provenance.source_id, "valorant-wiki");
    assert_eq!(provenance.source_url, Some(server.url("/valorant/images/a/ab/InventedKill.wav/revision/latest")));
    assert_eq!(provenance.license, License::PersonalUse);
    let attribution = provenance.attribution.unwrap_or_default();
    assert!(attribution.contains("© Riot Games") && attribution.contains("Valorant Wiki"), "{attribution}");

    let events = progress_events(&f);
    assert_eq!(events.len(), 1);
    assert_eq!((events[0].done, events[0].total, events[0].result.status), (1, 1, VoiceLineStatus::Imported));
    assert_eq!(events[0].agent_id, "jett");

    // The list shows it as added; importing it again skips it (with the existing clip).
    let page = f.core.agent_voice_lines("jett", false).await.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(page.lines[1].clip_id.as_deref(), Some(clip_id.as_str()));
    assert!(page.lines.iter().enumerate().all(|(i, l)| i == 1 || l.clip_id.is_none()));
    let audio_before = server.audio_hits();
    let summary = import(&f, &[LINES[1], LINES[0], LINES[1], " ", "NotOnThePage.wav"]).await;
    let got: Vec<_> = summary.results.iter().map(|r| (r.line_id.as_str(), r.status)).collect();
    assert_eq!(
        got,
        [(LINES[1], VoiceLineStatus::Skipped), (LINES[0], VoiceLineStatus::Imported), ("NotOnThePage.wav", VoiceLineStatus::Failed)]
    );
    assert_eq!(summary.results[0].clip_id.as_deref(), Some(clip_id.as_str()));
    assert!(summary.results[2].error.as_deref().is_some_and(|e| e.contains("no longer on the wiki page")));
    assert_eq!((summary.imported, summary.skipped, summary.failed), (1, 1, 1));
    assert_eq!(server.audio_hits(), audio_before + 1, "the duplicate was not downloaded");
    assert_eq!(f.core.library().all_clips().unwrap_or_default().len(), 2);
    let tagged = f.core.library().all_clips().unwrap_or_default().into_iter().find(|c| c.id != clip_id).unwrap_or_else(|| panic!());
    assert_eq!(tagged.tags.get(&Facet::LineType).cloned().unwrap_or_default(), ["select-lock-in"]);

    // Spike lines sound like real game callouts: flagged misleading (PRD §8.2).
    let summary = import(&f, &[SPIKE_LINE]).await;
    assert_eq!(summary.imported, 1, "{summary:?}");
    let spike = f.core.library().get_clip(summary.results[0].clip_id.as_deref().unwrap_or_default()).ok().flatten();
    let spike = spike.unwrap_or_else(|| panic!("spike clip"));
    assert!(spike.misleading);
    assert_eq!(spike.tags.get(&Facet::LineType).cloned().unwrap_or_default(), ["spike"]);

    // A line whose clip was deleted since is imported again.
    f.core.library().delete_clips(std::slice::from_ref(&clip_id)).unwrap_or_else(|e| panic!("{e}"));
    let summary = import(&f, &[LINES[1]]).await;
    assert_eq!((summary.imported, summary.skipped), (1, 0), "{summary:?}");
    assert_ne!(summary.results[0].clip_id.as_deref(), Some(clip_id.as_str()));
    let summary = import(&f, &[LINES[1]]).await;
    assert_eq!(summary.skipped, 1, "and then skipped: {summary:?}");

    // Bad requests.
    assert!(matches!(f.core.import_voice_lines("jett", vec![]).await, Err(CoreError::Invalid(_))));
    assert!(matches!(f.core.import_voice_lines("nobody", vec![LINES[0].into()]).await, Err(CoreError::NotFound(_))));
    assert!(matches!(f.core.agent_voice_lines("nobody", false).await, Err(CoreError::NotFound(_))));
    assert!(f.core.voice_line_audio("jett", "NotOnThePage.wav").await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bulk_imports_download_two_at_a_time_and_can_be_cancelled() {
    let server = WikiServer::start();
    let f = fixture(server.endpoints(), None);
    f.core.agent_voice_lines("jett", false).await.unwrap_or_else(|e| panic!("{e}"));
    server.gate.set_closed(true);

    let core = f.core.clone();
    let task = tokio::spawn(async move { core.import_voice_lines("jett", LINES.iter().map(|s| s.to_string()).collect()).await });
    let deadline = Instant::now() + Duration::from_secs(10);
    while server.active.load(Ordering::SeqCst) < 2 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(server.active.load(Ordering::SeqCst), 2, "two downloads run");
    assert_eq!(server.max_active.load(Ordering::SeqCst), 2, "never more than two");
    assert_eq!(server.audio_hits(), 2);

    f.core.cancel_voice_line_import();
    let summary = tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .unwrap_or_else(|_| panic!("cancel didn't stop the import"))
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|e| panic!("{e}"));
    server.gate.set_closed(false);
    assert!(summary.cancelled);
    assert_eq!((summary.imported, summary.skipped, summary.failed), (0, 0, 0));
    assert!(summary.results.iter().all(|r| r.status == VoiceLineStatus::Cancelled), "{summary:?}");
    assert_eq!(summary.results.iter().map(|r| r.line_id.as_str()).collect::<Vec<_>>(), LINES, "request order");
    assert!(f.core.library().all_clips().unwrap_or_default().is_empty());
    let events = progress_events(&f);
    assert_eq!(events.len(), 4);
    let mut done: Vec<u32> = events.iter().map(|e| e.done).collect();
    done.sort_unstable();
    assert_eq!(done, [1, 2, 3, 4]);
    assert!(events.iter().all(|e| e.total == 4));
    // No scratch files are left behind.
    let tmp = f.core.data_dir().join("tmp");
    let leftovers = std::fs::read_dir(&tmp).map(|d| d.count()).unwrap_or(0);
    assert_eq!(leftovers, 0, "scratch dirs in {}", tmp.display());

    // A later import is not affected by the earlier cancel.
    let summary = import(&f, &LINES[..3]).await;
    assert_eq!((summary.imported, summary.cancelled), (3, false), "{summary:?}");
    assert!(server.max_active.load(Ordering::SeqCst) <= 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn errors_say_what_happened() {
    let server = WikiServer::start();
    let f = fixture(server.endpoints(), Some(server.url("/feed.json")));

    // The page changed (not JSON any more).
    server.set("/api.php", "text/html", b"<!doctype html><p>Checking your browser</p>".to_vec());
    let err = f.core.agent_voice_lines("jett", true).await.unwrap_err().to_string();
    assert!(err.starts_with(WIKI_CHANGED), "{err}");

    // Kill-switch from the remote registry.
    server.set("/feed.json", "application/json", br#"{"sources": [{"id": "valorant-wiki", "enabled": false}]}"#.to_vec());
    let feed = f.core.explore_feed(true).await.unwrap_or_else(|e| panic!("{e}"));
    assert!(feed.sources.iter().any(|s| s.id == "valorant-wiki" && !s.enabled));
    let before = server.hits.lock().len();
    for err in [
        f.core.agent_voice_lines("jett", false).await.unwrap_err(),
        f.core.voice_line_audio("jett", LINES[0]).await.unwrap_err(),
        f.core.import_voice_lines("jett", vec![LINES[0].into()]).await.unwrap_err(),
    ] {
        assert!(matches!(err, CoreError::Invalid(ref m) if m.contains(WIKI_DISABLED)), "{err:?}");
    }
    assert_eq!(server.hits.lock().len(), before, "nothing fetched while switched off");

    // No connection.
    let offline = Endpoints { valorant_wiki_api: "http://127.0.0.1:9/api.php".into(), ..server.endpoints() };
    let f = fixture(offline, None);
    let err = f.core.agent_voice_lines("jett", false).await.unwrap_err().to_string();
    assert!(err.starts_with(WIKI_OFFLINE), "{err}");
}
