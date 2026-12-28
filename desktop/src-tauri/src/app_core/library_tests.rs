//! Library sync tests: deck deltas and the decks' version, play notifications, edits of the
//! active profile, random macro picks on release and Freesound links.

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use sounder_content::{ContentService, Endpoints};
use sounder_engine::{Engine, EngineConfig};
use sounder_library::{Library, LibraryChange};
use sounder_model::deck::ServerMsg;
use sounder_model::{Clip, ImportOptions, IntegrationSettings, MacroStep, PlayOutcome, Profile, Settings};
use tokio::runtime::Handle;

use super::imports::FREESOUND_KEY_NEEDED;
use super::{AppCore, CoreParts, Hold, MacroRun};
use crate::events::EV_LIBRARY_CHANGED;
use crate::events::tests::RecordingSink;
use crate::hotkeys::macros::StartedClips;
use crate::hotkeys::registrar::Registrar;
use crate::hotkeys::registrar::tests::FakeBackend;
use crate::hotkeys::{HotkeyHandler, HotkeyService};
use crate::platform::tests::FakePlatform;
use crate::playback::Origin;

struct Fixture {
    core: Arc<AppCore>,
    sink: Arc<RecordingSink>,
    dir: tempfile::TempDir,
}

fn fixture_with(settings: Settings, endpoints: Option<Endpoints>) -> Fixture {
    let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let library = Library::open(dir.path()).unwrap_or_else(|e| panic!("{e}"));
    let platform = Arc::new(FakePlatform::default());
    let rt = Handle::current();
    let hotkeys = HotkeyService::new(platform.clone(), rt.clone(), false);
    hotkeys.set_registrar(Registrar::spawn(Box::new(FakeBackend::default())).unwrap_or_else(|e| panic!("{e}")));
    let sink = Arc::new(RecordingSink::default());
    let content = ContentService::new(crate::setup::content_config(dir.path()))
        .map(|c| match endpoints {
            Some(endpoints) => c.with_endpoints(endpoints),
            None => c,
        })
        .map(Arc::new)
        .map_err(|e| e.to_string());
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
    Fixture { core, sink, dir }
}

fn fixture() -> Fixture {
    fixture_with(Settings::default(), None)
}

fn library_events(f: &Fixture) -> Vec<serde_json::Value> {
    f.sink.named(EV_LIBRARY_CHANGED)
}

fn sent_version(f: &Fixture) -> u64 {
    f.core.deck.sent_version.load(Ordering::SeqCst)
}

/// Import a half-second 16-bit mono tone.
async fn import_tone(f: &Fixture, name: &str) -> Clip {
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
    let path = f.dir.path().join(format!("{name}.wav"));
    std::fs::write(&path, bytes).unwrap_or_else(|e| panic!("{e}"));
    let results =
        f.core.import_files(vec![path.display().to_string()], ImportOptions::default()).await.unwrap_or_else(|e| panic!("{e}"));
    results[0].clip.clone().unwrap_or_else(|| panic!("{:?}", results[0].error))
}

// ---------- deck deltas and the decks' version ----------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changes_without_deck_content_still_get_an_empty_delta() {
    let f = fixture();
    // A hotkey edit that changes no clip label: the version moves, so the decks must move too,
    // or the next delta's base won't match theirs.
    let change = LibraryChange { version: 5, hotkeys_changed: true, ..Default::default() };
    match f.core.deck_delta(4, &change) {
        Some(ServerMsg::LibraryDelta { base_version: 4, version: 5, upserts, deletes, pages: None })
            if upserts.is_empty() && deletes.is_empty() => {}
        other => panic!("{other:?}"),
    }
    let profiles = LibraryChange { version: 5, profiles_changed: true, ..Default::default() };
    assert!(matches!(f.core.deck_delta(4, &profiles), Some(ServerMsg::LibraryDelta { version: 5, .. })));
    // Snapshots: presets changed, or the decks are already ahead.
    assert!(f.core.deck_delta(4, &LibraryChange { version: 5, presets_changed: true, ..Default::default() }).is_none());
    assert!(f.core.deck_delta(6, &change).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_sent_version_only_moves_when_a_delta_is_sent() {
    let f = fixture();
    let sent = sent_version(&f);
    assert!(!f.core.deck_running());
    f.core.handle_library_change(&LibraryChange { version: sent + 3, upserted: vec!["c_1".into()], ..Default::default() });
    assert_eq!(sent_version(&f), sent, "nothing was sent to a deck");
    assert_eq!(library_events(&f), vec![serde_json::json!({ "version": sent + 3 })]);
}

// ---------- plays ----------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plays_tell_the_ui_once_without_a_version_bump() {
    let f = fixture();
    let clip = import_tone(&f, "tone").await;
    let version = f.core.library().version();
    let before = library_events(&f).len();

    f.core.library().record_play(&clip.id).unwrap_or_else(|e| panic!("{e}"));
    f.core.note_play(&clip.id, true);
    f.core.note_play(&clip.id, false);
    f.core.handle_plays();
    let events = library_events(&f);
    assert_eq!(events.len(), before + 1);
    assert_eq!(events.last(), Some(&serde_json::json!({ "version": version })));
    assert_eq!(f.core.library().version(), version, "plays bump no version");

    f.core.handle_plays();
    assert_eq!(library_events(&f).len(), before + 1, "nothing new played");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_plays_delta_refreshes_recent_and_first_played_clips() {
    let f = fixture();
    let clip = import_tone(&f, "tone").await;
    let other = import_tone(&f, "other").await;
    f.core.library().record_play(&clip.id).unwrap_or_else(|e| panic!("{e}"));
    let sent = sent_version(&f);
    let Some(ServerMsg::LibraryDelta { base_version, version, upserts, deletes, pages }) =
        f.core.plays_delta(std::slice::from_ref(&clip.id))
    else {
        panic!("expected a delta");
    };
    assert_eq!((base_version, version), (sent, sent), "keeps the decks' version: no snapshot needed");
    assert!(deletes.is_empty());
    let upserted: Vec<&str> = upserts.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(upserted, [clip.id.as_str()], "only the first-played clip (its never-played facet changed)");
    let recent = pages.unwrap_or_default().into_iter().find(|p| p.id == "recent").unwrap_or_else(|| panic!("no recent page"));
    assert!(recent.clip_ids.contains(&clip.id));
    assert!(!recent.clip_ids.contains(&other.id));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plays_are_coalesced_by_the_background_forwarder() {
    let f = fixture();
    let clip = import_tone(&f, "tone").await;
    f.core.start_background();
    tokio::time::sleep(Duration::from_millis(150)).await;
    let before = library_events(&f).len();
    for _ in 0..3 {
        f.core.note_play(&clip.id, false);
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(library_events(&f).len(), before, "within the coalescing window");
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(library_events(&f).len(), before + 1, "one notification for the burst");
}

// ---------- active-profile edits ----------

/// A user profile (`id` empty = create).
fn custom_profile(id: &str, competitive: bool) -> Profile {
    Profile {
        id: id.into(),
        name: "Custom".into(),
        emoji: "🎮".into(),
        builtin: false,
        exe_names: Vec::new(),
        preset_id: None,
        deck_page_id: None,
        competitive,
        game_binds: Vec::new(),
        setup_hint: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn editing_the_active_profile_refreshes_visibility() {
    let f = fixture();
    let id = f.core.save_profile(custom_profile("", false)).unwrap_or_else(|e| panic!("{e}")).id;
    f.core.pin_profile(Some(id.clone())).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(f.core.active_profile_id(), id);
    assert!(!f.core.visibility().hide_misleading);

    // Not a profile switch (same id), but what may be shown changed.
    let before = library_events(&f).len();
    f.core.save_profile(custom_profile(&id, true)).unwrap_or_else(|e| panic!("{e}"));
    assert!(f.core.visibility().hide_misleading);
    assert_eq!(library_events(&f).len(), before + 1, "the UI re-queries what it shows");

    // Saving it unchanged tells nobody.
    f.core.save_profile(custom_profile(&id, true)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(library_events(&f).len(), before + 1);

    // Deleting the active competitive profile falls back to a non-competitive one.
    f.core.delete_profile(&id).unwrap_or_else(|e| panic!("{e}"));
    assert!(!f.core.visibility().hide_misleading);
    assert_eq!(library_events(&f).len(), before + 2);
}

// ---------- random macro picks ----------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn releasing_a_macro_releases_its_random_picks() {
    let f = fixture();
    let steps = [MacroStep::PlayRandom { collection_id: "col_1".into() }];
    let started = StartedClips::default();
    started.lock().push("c_pick".into());
    f.core.macro_runs.lock().insert("hk".into(), MacroRun { seq: 1, task: None, started });
    f.core.holds.lock().clips.insert("c_pick".into(), Hold { held: true, voices: Vec::new(), pressed_at: None });

    f.core.macro_released("hk", &steps);
    assert!(!f.core.holds.lock().clips.contains_key("c_pick"), "the picked hold-to-play clip stops");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pick_made_after_the_release_is_released_when_the_run_ends() {
    let f = fixture();
    let steps = [MacroStep::PlayRandom { collection_id: "col_1".into() }];
    let started = StartedClips::default();
    let picks = started.clone();
    let task = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        picks.lock().push("c_late".into());
    });
    f.core.macro_runs.lock().insert("hk".into(), MacroRun { seq: 7, task: Some(task), started });
    f.core.holds.lock().clips.insert("c_late".into(), Hold { held: true, voices: Vec::new(), pressed_at: None });

    f.core.macro_released("hk", &steps);
    assert!(f.core.holds.lock().clips.contains_key("c_late"), "not picked yet");
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(!f.core.holds.lock().clips.contains_key("c_late"));
    assert!(!f.core.macro_runs.lock().contains_key("hk"));
}

/// Start the engine without audio devices (blocks run on a timer).
fn start_headless(f: &Fixture) {
    let status = f.core.engine().start_headless(&f.core.settings().audio).unwrap_or_else(|e| panic!("{e}"));
    assert!(status.running, "{:?}", status.last_error);
}

/// A hold-to-play clip in a new manual collection; returns (clip, collection id).
async fn hold_to_play_collection(f: &Fixture) -> (Clip, String) {
    let clip = import_tone(f, "held").await;
    let mut patch = sounder_model::ClipPatch::default();
    let mut settings = clip.settings.clone();
    settings.playback_mode = sounder_model::PlaybackMode::HoldToPlay;
    patch.settings = Some(settings);
    f.core.library().update_clip(&clip.id, &patch).unwrap_or_else(|e| panic!("{e}"));
    let collection = sounder_model::Collection {
        id: String::new(),
        name: "Random".into(),
        emoji: "🎲".into(),
        sort: 0,
        on_deck: false,
        kind: sounder_model::CollectionKind::Manual { clip_ids: vec![clip.id.clone()] },
    };
    let saved = f.core.library().save_collection(&collection).unwrap_or_else(|e| panic!("{e}"));
    (clip, saved.id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_play_through_the_core_notifies_the_ui_once() {
    let f = fixture();
    let clip = import_tone(&f, "tone").await;
    start_headless(&f);
    f.core.start_background();
    tokio::time::sleep(Duration::from_millis(150)).await;
    let before = library_events(&f).len();

    let outcome = f.core.play(&clip.id, Origin::Ui).unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(outcome, PlayOutcome::Started { .. }), "{outcome:?}");
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!(library_events(&f).len(), before + 1, "one notification after the coalescing window");
    let played = f.core.library().get_clip(&clip.id).unwrap_or_else(|e| panic!("{e}")).unwrap_or_else(|| panic!("gone"));
    assert_eq!(played.play_count, 1);
    f.core.engine().stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_pick_of_an_earlier_run_is_handed_to_the_newer_press() {
    let f = fixture();
    let newer = StartedClips::default();
    newer.lock().push("c_newer".into());
    let pending = tokio::spawn(async {});
    f.core.macro_runs.lock().insert("hk".into(), MacroRun { seq: 2, task: Some(pending), started: newer.clone() });

    // Run 1 finished after run 2 was pressed and is still held: run 2's release takes its pick.
    let release = f.core.finish_macro_run("hk", 1, vec!["c_static".into()], vec!["c_late".into(), "c_newer".into()]);
    assert!(release.is_empty(), "{release:?}");
    assert_eq!(*newer.lock(), ["c_newer", "c_late"]);
    assert!(f.core.macro_runs.lock().contains_key("hk"));

    // Run 2 was released too: run 1 releases its own clips now.
    f.core.macro_runs.lock().get_mut("hk").map(|run| run.task.take());
    let release = f.core.finish_macro_run("hk", 1, vec!["c_static".into()], vec!["c_late".into()]);
    assert_eq!(release, ["c_static", "c_late"]);

    // The latest run itself finishing: its entry goes away.
    let release = f.core.finish_macro_run("hk", 2, Vec::new(), vec!["c_newer".into()]);
    assert_eq!(release, ["c_newer"]);
    assert!(!f.core.macro_runs.lock().contains_key("hk"));
}

/// The real press → `PlayRandom` → hold → release path (a one-clip collection, so both runs
/// pick the same clip; the hand-over itself is covered above).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_random_pick_of_an_earlier_press_is_released_with_the_newer_press() {
    let mut settings = Settings::default();
    settings.playback.spam_guard.enabled = false;
    let f = fixture_with(settings, None);
    let (clip, collection_id) = hold_to_play_collection(&f).await;
    start_headless(&f);
    let steps = Arc::new(vec![MacroStep::Wait { ms: 80 }, MacroStep::PlayRandom { collection_id }]);

    // Tap, then press again before the first run made its pick.
    f.core.macro_pressed("hk", "Random", steps.clone());
    f.core.macro_released("hk", &steps);
    f.core.macro_pressed("hk", "Random", steps.clone());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(f.core.holds.lock().clips.get(&clip.id).is_some_and(|h| h.held), "the second press still holds");

    // Releasing the second press releases every pick, including the first run's late one.
    f.core.macro_released("hk", &steps);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!f.core.holds.lock().clips.contains_key(&clip.id), "{:?}", f.core.holds.lock().clips);
    assert!(!f.core.macro_runs.lock().contains_key("hk"));
    f.core.engine().stop();
}

// ---------- Freesound links ----------

const FREESOUND_LINK: &str = "https://freesound.org/people/bob/sounds/12345/";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn freesound_links_without_a_key_explain_what_is_needed() {
    let f = fixture();
    let result = f.core.import_url(FREESOUND_LINK.into(), ImportOptions::default()).await.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(result.error.as_deref(), Some(FREESOUND_KEY_NEEDED));
    let inspection = f.core.inspect_url(FREESOUND_LINK).await.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(inspection.blocked_reason.as_deref(), Some(FREESOUND_KEY_NEEDED));
}

/// A local HTTP server answering 404 to everything; returns its base URL.
fn not_found_server() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| panic!("{e}"));
    let addr = listener.local_addr().unwrap_or_else(|e| panic!("{e}"));
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    });
    format!("http://{addr}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn freesound_links_with_a_key_use_the_api() {
    let base = not_found_server();
    let settings = Settings {
        integrations: IntegrationSettings { freesound_api_key: Some("key".into()), ..Default::default() },
        ..Default::default()
    };
    let endpoints = Endpoints { freesound_api: format!("{base}/apiv2"), ..Default::default() };
    let f = fixture_with(settings, Some(endpoints));
    let inspection = f.core.inspect_url(FREESOUND_LINK).await.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(inspection.blocked_reason, None);
    let result = f.core.import_url(FREESOUND_LINK.into(), ImportOptions::default()).await.unwrap_or_else(|e| panic!("{e}"));
    let error = result.error.unwrap_or_default();
    assert!(error.contains("Freesound sound 12345 doesn't exist"), "{error}");
}
