//! Core tests against the sibling crates' current behaviour (temp-dir library, engine without
//! devices, stub deck server) with a recording sink, a fake OS and a fake shortcut backend.
//! Tests that need the real library or engine are `#[ignore]`d with the crate they need.

use std::sync::Arc;
use std::time::{Duration, Instant};

use sounder_content::ContentService;
use sounder_engine::{Engine, EngineConfig, VolumeTarget};
use sounder_library::{Library, LibraryChange};
use sounder_model::deck::{ClientMsg, ErrorCode, ServerMsg};
use sounder_model::{
    ClipQuery, DEFAULT_PROFILE_ID, EngineStatus, FreesoundHit, Hotkey, ImportOptions, License, MacroStep,
    PlayOutcome, Settings, Trigger, VALORANT_PROFILE_ID,
};
use sounder_server::{DeckBackend, PressedClip};
use tokio::runtime::Handle;

use super::{AppCore, CoreError, CoreParts, DeckBridge, Holds, EARLY_RELEASE_TTL};
use crate::events::tests::RecordingSink;
use crate::events::{EV_DEVICES, EV_IMPORT_PROGRESS, EV_LIBRARY_CHANGED, EV_STATE};
use crate::hotkeys::registrar::Registrar;
use crate::hotkeys::registrar::tests::FakeBackend;
use crate::hotkeys::{HotkeyHandler, HotkeyInput, HotkeyService, accel};
use crate::platform::tests::FakePlatform;
use crate::playback::Origin;
use crate::settings_apply::MAX_VOLUME_DB;

const VALORANT_EXE: &str = "VALORANT-Win64-Shipping.exe";

struct Fixture {
    core: Arc<AppCore>,
    sink: Arc<RecordingSink>,
    platform: Arc<FakePlatform>,
    backend: FakeBackend,
    _dir: tempfile::TempDir,
}

fn fixture_with(settings: Settings) -> Fixture {
    let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let library = Library::open(dir.path()).unwrap_or_else(|e| panic!("{e}"));
    let platform = Arc::new(FakePlatform::default());
    let rt = Handle::current();
    let hotkeys = HotkeyService::new(platform.clone(), rt.clone(), false);
    let backend = FakeBackend::default();
    hotkeys.set_registrar(Registrar::spawn(Box::new(backend.clone())).unwrap_or_else(|e| panic!("{e}")));
    let sink = Arc::new(RecordingSink::default());
    let content = ContentService::new(crate::setup::content_config(dir.path())).map(Arc::new).map_err(|e| e.to_string());
    let core = AppCore::new(CoreParts {
        engine: Engine::new(EngineConfig::default()),
        library,
        content,
        data_dir: dir.path().to_path_buf(),
        sink: sink.clone(),
        platform: platform.clone(),
        hotkeys,
        rt,
        app_version: "0.0.0-test".into(),
        settings,
    });
    Fixture { core, sink, platform, backend, _dir: dir }
}

fn fixture() -> Fixture {
    fixture_with(Settings::default())
}

/// A fixture whose deck server uses a free port, so tests that start it can run in parallel
/// (and next to a Sounder on the default port).
fn deck_fixture() -> Fixture {
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or_else(|e| panic!("{e}"));
    let mut settings = Settings::default();
    settings.deck.port = port;
    fixture_with(settings)
}

/// Let coalesced events and spawned tasks run.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(120)).await;
}

fn hotkey(id: &str, accelerator: &str) -> Hotkey {
    Hotkey {
        id: id.into(),
        name: String::new(),
        enabled: true,
        profile_id: None,
        trigger: Trigger::Shortcut { accelerator: accelerator.into() },
        // The library rejects macros that reference clips it doesn't have, so use a clip-free step.
        steps: vec![MacroStep::StopAll],
    }
}

// ---------- state, settings, audio controls ----------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn app_state_describes_the_app() {
    let f = fixture();
    let state = f.core.app_state();
    assert_eq!(state.version, "0.0.0-test");
    assert_eq!(state.platform, super::platform_name());
    assert_eq!(state.active_profile_id, DEFAULT_PROFILE_ID);
    assert!(state.profile_auto);
    assert_eq!(state.settings, Settings::default());
    assert_eq!(state.data_dir, f._dir.path().display().to_string());
    assert!(!state.deck.listening, "the deck server is off until enabled");
    assert_eq!(state.deck.server_id, f.core.deck_server_id());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fx_toggle_updates_settings_tray_and_ui() {
    let f = fixture();
    f.core.start_background();
    f.core.set_fx_enabled(true);
    assert!(f.core.settings().voice.fx_enabled);
    f.core.toggle_fx();
    assert!(!f.core.settings().voice.fx_enabled);
    assert_eq!(*f.sink.fx.lock(), vec![true, false]);
    settle().await;
    let states = f.sink.named(EV_STATE);
    assert!(!states.is_empty(), "state change is emitted");
    let last = states.last().cloned().unwrap_or_default();
    assert_eq!(last["settings"]["voice"]["fxEnabled"], serde_json::json!(false));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn volumes_and_mute_are_stored() {
    let f = fixture();
    f.core.set_volume(VolumeTarget::Voice, 1000.0);
    f.core.set_volume(VolumeTarget::Monitor, f32::NAN);
    f.core.set_mic_muted(true);
    let s = f.core.settings();
    assert_eq!(s.audio.voice_volume_db, MAX_VOLUME_DB);
    assert_eq!(s.audio.monitor_volume_db, 0.0);
    assert!(s.audio.mic_muted);
    f.core.toggle_mic_mute();
    assert!(!f.core.settings().audio.mic_muted);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn engine_errors_are_toasted_once_and_latency_is_kept() {
    let f = fixture();
    f.core.on_engine_status(EngineStatus { chain_latency_ms: 4.0, ..Default::default() });
    f.core.on_engine_status(EngineStatus { last_error: Some("device lost".into()), ..Default::default() });
    f.core.on_engine_status(EngineStatus { last_error: Some("device lost".into()), ..Default::default() });
    let toasts = f.sink.toasts();
    assert_eq!(toasts.iter().filter(|t| t.contains("device lost")).count(), 1, "{toasts:?}");
    assert_eq!(f.core.engine_status().chain_latency_ms, 4.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn starting_without_audio_devices_reports_the_error() {
    let f = fixture();
    let status = f.core.start_engine();
    if !status.running {
        assert!(status.last_error.is_some());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn device_changes_push_the_new_device_list() {
    let f = fixture();
    f.core.on_devices_changed();
    // The enumeration runs off the engine-event pump thread.
    settle().await;
    let pushed = f.sink.named(EV_DEVICES);
    assert_eq!(pushed.len(), 1, "{pushed:?}");
    assert!(pushed[0]["inputs"].is_array() && pushed[0]["outputs"].is_array(), "{:?}", pushed[0]);
    assert!(pushed[0]["virtualCableInstalled"].is_boolean(), "{:?}", pushed[0]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_explicit_fx_change_or_panic_ends_a_preset_audition() {
    let f = fixture();
    f.core.audition_chain(Some(sounder_model::ChainSpec::default())).unwrap();
    assert!(f.core.auditioning());
    f.core.set_fx_enabled(false);
    assert!(!f.core.auditioning(), "FX off (tray, hotkey, deck) must end the audition");

    f.core.audition_chain(Some(sounder_model::ChainSpec::default())).unwrap();
    let mut s = f.core.settings();
    s.voice.fx_enabled = !s.voice.fx_enabled;
    f.core.update_settings(s);
    assert!(!f.core.auditioning(), "an FX change through settings ends it too");

    f.core.audition_chain(Some(sounder_model::ChainSpec::default())).unwrap();
    f.core.panic();
    assert!(!f.core.auditioning());

    f.core.audition_chain(Some(sounder_model::ChainSpec::default())).unwrap();
    f.core.end_audition();
    assert!(!f.core.auditioning(), "hiding the window to the tray calls end_audition");
    f.core.audition_chain(None).unwrap();
    assert!(!f.core.auditioning());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn update_settings_sanitizes_and_applies_the_pin() {
    let f = fixture();
    let mut s = Settings::default();
    s.audio.voice_volume_db = 99.0;
    s.ui.pinned_profile_id = Some(VALORANT_PROFILE_ID.into());
    let state = f.core.update_settings(s);
    assert_eq!(state.settings.audio.voice_volume_db, MAX_VOLUME_DB);
    assert_eq!(state.active_profile_id, VALORANT_PROFILE_ID);
    assert!(!state.profile_auto);
    assert!(f.core.visibility().hide_misleading, "VALORANT is competitive");
}

// ---------- profiles & auto-PTT ----------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn foreground_game_switches_profile_and_visibility() {
    let f = fixture();
    assert!(!f.core.visibility().hide_misleading);
    f.core.evaluate_profile(Some(VALORANT_EXE.into()));
    assert_eq!(f.core.active_profile_id(), VALORANT_PROFILE_ID);
    assert!(f.core.visibility().hide_misleading);
    assert!(!f.sink.named(EV_LIBRARY_CHANGED).is_empty(), "visibility change makes the UI re-query");
    f.core.evaluate_profile(Some("explorer.exe".into()));
    assert_eq!(f.core.active_profile_id(), DEFAULT_PROFILE_ID);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pinning_overrides_detection() {
    let f = fixture();
    *f.platform.foreground.lock() = Some(VALORANT_EXE.into());
    let state = f.core.pin_profile(Some("pr_cs2".into())).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.active_profile_id, "pr_cs2");
    assert!(!state.profile_auto);
    assert!(matches!(f.core.pin_profile(Some("pr_nope".into())), Err(CoreError::NotFound(_))));
    let state = f.core.pin_profile(None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.active_profile_id, VALORANT_PROFILE_ID, "auto-detect resumes");
    assert!(state.profile_auto);
    assert!(f.core.settings().ui.pinned_profile_id.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn builtin_profiles_cannot_be_deleted() {
    let f = fixture();
    assert!(matches!(f.core.delete_profile(DEFAULT_PROFILE_ID), Err(CoreError::Invalid(_))));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn auto_ptt_presses_while_clips_play_and_panic_releases() {
    let mut settings = Settings::default();
    settings.hotkeys.auto_press_game_ptt = Some("V".into());
    let f = fixture_with(settings);
    f.core.on_clips_active(true);
    f.core.on_clips_active(true);
    assert_eq!(*f.platform.keys.lock(), vec![("V".to_string(), true)], "pressed once");
    f.core.set_fx_enabled(true);
    f.core.panic();
    assert_eq!(f.platform.keys.lock().last(), Some(&("V".to_string(), false)));
    assert!(!f.core.settings().voice.fx_enabled, "panic bypasses FX");
    f.core.on_clips_active(false);
    assert_eq!(f.platform.keys.lock().len(), 2, "nothing left to release");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn auto_ptt_never_presses_in_competitive_profiles() {
    let mut settings = Settings::default();
    settings.hotkeys.auto_press_game_ptt = Some("V".into());
    let f = fixture_with(settings);
    f.core.evaluate_profile(Some(VALORANT_EXE.into()));
    f.core.on_clips_active(true);
    assert!(f.platform.keys.lock().is_empty());
}

// ---------- playback ----------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unknown_clips_are_not_found() {
    let f = fixture();
    assert!(matches!(f.core.play("c_missing", Origin::Ui), Err(CoreError::NotFound(_))));
    assert!(matches!(f.core.preview_clip("c_missing"), Err(CoreError::NotFound(_))));
    f.core.release_clip("c_missing");
    f.core.stop_clip("c_missing");
    f.core.stop_all();
    assert!(f.core.delete_clips(&["c_missing".to_string()]).is_ok());
}

#[test]
fn a_release_handled_before_its_press_cancels_the_hold() {
    let mut holds = Holds::default();
    let pressed = Instant::now();
    let released = pressed + Duration::from_millis(5);
    holds.note_early_release("c_1", released);
    assert!(!holds.begin("c_1", pressed), "the press was already released");
    assert!(holds.begin("c_1", pressed), "the early release is consumed");
    assert!(holds.clips["c_1"].held);
}

#[test]
fn an_older_release_does_not_cancel_a_new_press() {
    let mut holds = Holds::default();
    let released = Instant::now();
    holds.note_early_release("c_1", released);
    assert!(holds.begin("c_1", released + Duration::from_millis(300)));
    assert!(holds.begin("c_2", released), "other clips are unaffected");
}

#[test]
fn early_releases_expire_and_clear() {
    let mut holds = Holds::default();
    let t0 = Instant::now();
    holds.note_early_release("c_old", t0);
    holds.note_early_release("c_new", t0 + EARLY_RELEASE_TTL + Duration::from_secs(1));
    assert!(!holds.early.contains_key("c_old"));
    assert!(holds.early.contains_key("c_new"));
    holds.begin("c_x", t0);
    holds.clear();
    assert!(holds.clips.is_empty() && holds.early.is_empty());
}

// ---------- hotkeys ----------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn system_hotkey_toggles_fx_on_press_only() {
    let mut settings = Settings::default();
    settings.hotkeys.toggle_fx = Some("Control+Shift+F".into());
    let f = fixture_with(settings);
    f.core.start_background();
    f.core.refresh_hotkeys();
    let accelerator = accel::normalize("Control+Shift+F", false).unwrap_or_else(|e| panic!("{e}"));
    f.core.hotkeys().process(HotkeyInput::Key { accel: accelerator.clone(), pressed: true });
    assert!(f.core.settings().voice.fx_enabled);
    f.core.hotkeys().process(HotkeyInput::Key { accel: accelerator, pressed: false });
    assert!(f.core.settings().voice.fx_enabled, "release does nothing");
    settle().await;
    assert!(f.backend.registered.lock().iter().any(|a| a.contains('F')), "{:?}", f.backend.registered.lock());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn handler_actions_map_to_core_calls() {
    let f = fixture();
    let handler: &dyn HotkeyHandler = &*f.core;
    use crate::hotkeys::bindings::SystemAction;
    handler.system_action(SystemAction::ToggleMicMute, true);
    assert!(f.core.settings().audio.mic_muted);
    handler.system_action(SystemAction::ToggleMicMute, false);
    assert!(f.core.settings().audio.mic_muted, "release is ignored");
    handler.notify(sounder_model::ToastLevel::Info, "hello".into());
    assert!(f.sink.toasts().contains(&"hello".to_string()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn saving_a_hotkey_normalizes_and_probes_the_os() {
    let f = fixture();
    let saved = f.core.save_hotkey(hotkey("", "ctrl+alt+1")).await.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(saved.trigger, Trigger::Shortcut { accelerator: "Control+Alt+1".into() });
    assert!(!saved.name.is_empty(), "blank names get the trigger label");

    f.backend.taken.lock().insert("Control+Alt+9".into());
    let err = f.core.save_hotkey(hotkey("", "Control+Alt+9")).await.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(err.contains("refused"), "{err}");

    let conflicts = f.core.check_hotkey_conflicts(hotkey("h_x", "Control+Alt+9")).await.unwrap_or_else(|e| panic!("{e}"));
    assert!(conflicts.iter().any(|c| c.kind == sounder_model::ConflictKind::Unavailable), "{conflicts:?}");

    let err = f.core.save_hotkey(hotkey("", "Shift")).await.err();
    assert!(matches!(err, Some(CoreError::Invalid(_))));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn suspending_hotkeys_reaches_the_service() {
    let f = fixture();
    f.core.set_hotkeys_suspended(true);
    assert!(f.core.hotkeys().is_suspended());
    f.core.set_hotkeys_suspended(false);
    assert!(!f.core.hotkeys().is_suspended());
}

// ---------- library sync ----------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn library_changes_reach_the_ui() {
    let f = fixture();
    let change = LibraryChange { version: 7, deleted: vec!["c_gone".into()], ..Default::default() };
    f.core.handle_library_change(&change);
    let events = f.sink.named(EV_LIBRARY_CHANGED);
    assert_eq!(events, vec![serde_json::json!({ "version": 7 })]);
}

// ---------- deck ----------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pairing_starts_the_server_and_cancel_stops_it() {
    let f = deck_fixture();
    assert!(!f.core.deck_running());
    f.core.begin_pairing().await.unwrap_or_else(|e| panic!("{e}"));
    assert!(f.core.deck_running());
    assert!(f.core.pairing_open());
    assert!(f.core.settings().deck.enabled, "pairing enables the deck");
    assert_eq!(f.core.deck_info().server_id, f.core.deck_server_id());

    f.core.cancel_pairing().await;
    assert!(!f.core.pairing_open());
    assert!(!f.core.deck_running(), "nothing paired: the server stops");

    f.core.revoke_device("d_unknown").await.unwrap_or_else(|e| panic!("{e}"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deck_bridge_answers_messages() {
    let f = fixture();
    let bridge = DeckBridge::new(&f.core);
    let reply = bridge.handle("d_1", ClientMsg::Ping { ts: 5 });
    assert!(matches!(reply, Some(ServerMsg::Pong { ts: 5, .. })), "{reply:?}");

    let reply = bridge.handle(
        "d_1",
        ClientMsg::Hello { device_id: "d_1".into(), token: "t".into(), proto: 1, app_version: "1".into() },
    );
    assert!(matches!(reply, Some(ServerMsg::Error { code: ErrorCode::BadRequest, .. })), "{reply:?}");

    let reply = bridge.handle("d_1", ClientMsg::Query { request_id: "r1".into(), query: ClipQuery::default() });
    assert!(matches!(reply, Some(ServerMsg::QueryResult { ref request_id, total: 0, .. }) if request_id == "r1"), "{reply:?}");

    let reply = bridge.handle("d_1", ClientMsg::Play { clip_id: "c_missing".into() });
    assert!(matches!(reply, Some(ServerMsg::Error { code: ErrorCode::UnknownClip, .. })), "{reply:?}");

    let reply = bridge.handle("d_1", ClientMsg::Preview { request_id: "r2".into(), clip_id: "c_missing".into() });
    assert!(matches!(reply, Some(ServerMsg::Error { code: ErrorCode::UnknownClip, request_id: Some(_), .. })));

    assert!(matches!(bridge.handle("d_1", ClientMsg::RequestSnapshot), Some(ServerMsg::LibrarySnapshot { .. })));
    assert!(bridge.handle("d_1", ClientMsg::SetFx { enabled: true }).is_none());
    assert!(f.core.settings().voice.fx_enabled);
    assert!(bridge.state().fx_enabled);

    bridge.device_status("d_1", true, Some(12));
    assert!(!bridge.verify_device("d_1", "wrong"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deck_bridge_outliving_the_core_degrades() {
    let f = fixture();
    let bridge = DeckBridge::new(&f.core);
    let Fixture { core, _dir, .. } = f;
    drop(core);
    assert!(!bridge.verify_device("d_1", "t"));
    assert!(bridge.register_device("Phone", "android").is_err());
    assert!(matches!(bridge.handle("d_1", ClientMsg::StopAll), Some(ServerMsg::Error { code: ErrorCode::Internal, .. })));
    assert!(matches!(bridge.snapshot(), ServerMsg::LibrarySnapshot { version: 0, .. }));
    drop(_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_deck_releases_only_the_clips_still_held() {
    let f = fixture();
    let bridge = DeckBridge::new(&f.core);
    let pressed = |clip_id: &str, handled_at: Instant| PressedClip { clip_id: clip_id.into(), handled_at };
    assert!(f.core.holds.lock().begin("c_held", Instant::now()));
    // The phone lost Wi-Fi with a finger on `c_held`; `c_tap` was a plain play.
    let now = Instant::now();
    bridge.release_pressed("d_1", vec![pressed("c_held", now), pressed("c_tap", now)]);
    {
        let holds = f.core.holds.lock();
        assert!(!holds.clips.contains_key("c_held"), "the hold ended");
        assert!(holds.early.is_empty(), "no early release is noted for clips that were not held");
    }

    // The phone reconnected and pressed `c_held` again before the old connection timed out:
    // the stale connection must not end the newer hold.
    let stale = Instant::now();
    std::thread::sleep(Duration::from_millis(2));
    assert!(f.core.holds.lock().begin("c_held", Instant::now()));
    bridge.release_pressed("d_1", vec![pressed("c_held", stale)]);
    assert!(f.core.holds.lock().clips.get("c_held").is_some_and(|h| h.held), "the newer press keeps holding");
}

// ---------- explore & import ----------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn url_import_failures_are_results_with_progress() {
    let f = fixture();
    assert!(matches!(f.core.import_url("   ".into(), ImportOptions::default()).await, Err(CoreError::Invalid(_))));
    let url = "https://example.invalid/clip.mp3";
    let result = f.core.import_url(url.into(), ImportOptions::default()).await.unwrap_or_else(|e| panic!("{e}"));
    if let Some(error) = &result.error {
        assert!(error.starts_with("Download failed"), "{error}");
        let stages: Vec<String> = f
            .sink
            .named(EV_IMPORT_PROGRESS)
            .into_iter()
            .filter(|p| p["input"] == url)
            .filter_map(|p| p["stage"].as_str().map(str::to_string))
            .collect();
        assert_eq!(stages.first().map(String::as_str), Some("resolving"));
        assert_eq!(stages.last().map(String::as_str), Some("failed"));
    }
    assert!(!f._dir.path().join("tmp").read_dir().is_ok_and(|mut d| d.next().is_some()), "scratch dirs are removed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn freesound_needs_an_api_key() {
    let f = fixture();
    let err = f.core.freesound_search("door", 1).await.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(err.contains("API key"), "{err}");
    let hit = FreesoundHit {
        id: 1,
        name: "Door".into(),
        username: "bob".into(),
        duration_s: 1.0,
        license: License::CcBy,
        license_url: String::new(),
        preview_url: String::new(),
        page_url: String::new(),
        tags: Vec::new(),
        attribution: String::new(),
    };
    assert!(matches!(f.core.import_freesound(hit, ImportOptions::default()).await, Err(CoreError::Invalid(_))));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_import_reports_each_file() {
    let f = fixture();
    let results = f
        .core
        .import_files(vec!["/nonexistent/a.wav".into(), "/nonexistent/b.wav".into()], ImportOptions::default())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|r| r.error.is_some()));
    let failed = f.sink.named(EV_IMPORT_PROGRESS).into_iter().filter(|p| p["stage"] == "failed").count();
    assert_eq!(failed, 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn taxonomy_and_feeds_are_available() {
    let f = fixture();
    assert!(!f.core.taxonomy().is_empty());
    assert!(f.core.explore_feed(false).await.is_ok());
    assert!(f.core.tool_status().await.is_ok());
    let inspection = f.core.inspect_url("  https://example.invalid/x  ").await;
    assert!(inspection.is_ok());
}

// ---------- shutdown ----------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_stops_everything_once() {
    let f = deck_fixture();
    f.core.start_background();
    f.core.begin_pairing().await.unwrap_or_else(|e| panic!("{e}"));
    f.core.set_fx_enabled(true);
    let core = f.core.clone();
    tokio::task::spawn_blocking(move || {
        core.shutdown();
        core.shutdown();
    })
    .await
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(f.core.is_shutting_down());
    assert!(!f.core.deck_running());
    f.core.deck_reconcile().await;
    assert!(!f.core.deck_running(), "no restart after shutdown");
    f.sink.clear();
    assert!(f.sink.events.lock().is_empty());
}

// ---------- needs the real sibling crates ----------

fn write_tone(path: &std::path::Path) {
    let rate = 48_000u32;
    let samples: Vec<i16> =
        (0..rate / 2).map(|i| ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 12_000.0) as i16).collect();
    let data_len = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data_len as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap_or_else(|e| panic!("{e}"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn imported_clips_can_be_queried_favorited_and_deleted() {
    let f = fixture();
    let wav = f._dir.path().join("tone.wav");
    write_tone(&wav);
    let results = f
        .core
        .import_files(vec![wav.display().to_string()], ImportOptions::default())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let clip = results[0].clip.clone().unwrap_or_else(|| panic!("{:?}", results[0].error));
    let page = f.core.query_clips(ClipQuery { limit: Some(100_000), ..Default::default() }).unwrap_or_else(|e| panic!("{e}"));
    assert!(page.clips.iter().any(|c| c.id == clip.id));
    let fav = f.core.library().toggle_favorite(&clip.id).unwrap_or_else(|e| panic!("{e}"));
    assert!(fav.is_favorite);
    f.core.delete_clips(std::slice::from_ref(&clip.id)).unwrap_or_else(|e| panic!("{e}"));
    assert!(f.core.library().get_clip(&clip.id).unwrap_or_else(|e| panic!("{e}")).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn library_changes_are_forwarded_from_the_library() {
    let f = fixture();
    f.core.start_background();
    let wav = f._dir.path().join("tone.wav");
    write_tone(&wav);
    let _ = f.core.import_files(vec![wav.display().to_string()], ImportOptions::default()).await;
    settle().await;
    assert!(!f.sink.named(EV_LIBRARY_CHANGED).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hold_to_play_clip_stops_on_release() {
    let f = fixture();
    // No audio devices needed: the headless engine runs blocks on a timer.
    let status = f.core.engine().start_headless(&f.core.settings().audio).unwrap_or_else(|e| panic!("{e}"));
    assert!(status.running, "{:?}", status.last_error);
    let wav = f._dir.path().join("tone.wav");
    write_tone(&wav);
    let results = f
        .core
        .import_files(vec![wav.display().to_string()], ImportOptions::default())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let clip = results[0].clip.clone().unwrap_or_else(|| panic!("{:?}", results[0].error));
    let mut patch = sounder_model::ClipPatch::default();
    let mut settings = clip.settings.clone();
    settings.playback_mode = sounder_model::PlaybackMode::HoldToPlay;
    patch.settings = Some(settings);
    f.core.library().update_clip(&clip.id, &patch).unwrap_or_else(|e| panic!("{e}"));
    let outcome = f.core.play(&clip.id, Origin::Ui).unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(outcome, PlayOutcome::Started { .. }));
    f.core.release_clip(&clip.id);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!f.core.engine().is_clip_playing(&clip.id));
}
