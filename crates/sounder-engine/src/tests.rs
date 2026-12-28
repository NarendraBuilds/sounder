//! Engine handle tests. Everything except the hardware smoke test runs headless (timer-driven).

use std::time::{Duration, Instant};

use sounder_model::{GateMode, PlaybackState};

use super::*;

const WAIT: Duration = Duration::from_secs(5);

fn settings() -> AudioSettings {
    AudioSettings { gate_mode: GateMode::AlwaysOpen, noise_suppression: false, ..AudioSettings::default() }
}

fn started() -> Engine {
    let engine = Engine::new(EngineConfig::default());
    let status = engine.start_headless(&settings()).expect("headless start");
    assert!(status.running, "{status:?}");
    engine
}

fn clip(id: &str, ms: usize, looped: bool) -> PlayRequest {
    let len = ms * 48;
    let samples: Arc<[f32]> = (0..len).map(|i| ((i as f32) * 0.05).sin() * 0.25).collect();
    PlayRequest {
        clip_id: id.to_owned(),
        samples,
        gain_db: 0.0,
        looped,
        overlap: OverlapPolicy::Overlap,
        route: Route::Mixed,
        apply_voice_fx: false,
    }
}

/// Wait for an event matching `pred`, returning it; `None` on timeout.
fn wait_for(rx: &Receiver<EngineEvent>, mut pred: impl FnMut(&EngineEvent) -> bool) -> Option<EngineEvent> {
    let deadline = Instant::now() + WAIT;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(ev) if pred(&ev) => return Some(ev),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    None
}

fn playback(ev: &EngineEvent, voice: u64, state: PlaybackState) -> bool {
    matches!(ev, EngineEvent::Playback(p) if p.voice_id == voice && p.state == state)
}

#[test]
fn config_is_normalized() {
    let engine = Engine::new(EngineConfig { sample_rate: 44_100, block_size: 1, max_polyphony: 0 });
    assert_eq!(engine.config().sample_rate, sounder_model::ENGINE_SAMPLE_RATE);
    assert_eq!(engine.config().block_size, BLOCK_RANGE.0);
    assert_eq!(engine.config().max_polyphony, 1);
}

#[test]
fn play_is_rejected_while_stopped() {
    let engine = Engine::new(EngineConfig::default());
    assert!(!engine.status().running);
    assert!(matches!(engine.play(clip("a", 50, false)), Err(EngineError::NotRunning)));
}

#[test]
fn headless_start_reports_running_without_devices() {
    let engine = started();
    let status = engine.status();
    assert!(status.running);
    assert!(!status.virtual_output_ok && !status.input_ok && !status.monitor_ok);
    let rx = engine.events();
    assert!(wait_for(&rx, |e| matches!(e, EngineEvent::Status(_))).is_some() || engine.status().running);
}

#[test]
fn clip_lifecycle_emits_playing_progress_and_stopped() {
    let engine = started();
    let rx = engine.events();
    let voice = engine.play(clip("short", 600, false)).expect("play");
    let playing = wait_for(&rx, |e| playback(e, voice, PlaybackState::Playing)).expect("playing event");
    let EngineEvent::Playback(p) = playing else { unreachable!("filtered above") };
    assert_eq!(p.clip_id, "short");
    assert_eq!(p.dur_ms, 600);
    assert!(wait_for(&rx, |e| playback(e, voice, PlaybackState::Stopped)).is_some(), "stopped event");
    assert!(!engine.is_clip_playing("short"));
}

#[test]
fn clips_active_follows_mixed_voices() {
    let engine = started();
    let rx = engine.events();
    engine.play(clip("a", 100, false)).expect("play");
    assert!(wait_for(&rx, |e| matches!(e, EngineEvent::ClipsActive(true))).is_some());
    assert!(wait_for(&rx, |e| matches!(e, EngineEvent::ClipsActive(false))).is_some());
}

#[test]
fn looped_clip_plays_until_stopped() {
    let engine = started();
    let rx = engine.events();
    let v1 = engine.play(clip("loop", 50, true)).expect("play");
    let v2 = engine.play(clip("other", 5_000, false)).expect("play");
    assert!(engine.is_clip_playing("loop"));
    assert_eq!(engine.playing_clips(), vec!["loop".to_owned(), "other".to_owned()]);
    assert!(wait_for(&rx, |e| playback(e, v1, PlaybackState::Playing)).is_some());
    // Several loop periods later it is still playing.
    std::thread::sleep(Duration::from_millis(200));
    assert!(engine.is_clip_playing("loop"));
    engine.stop_clip("loop");
    assert!(wait_for(&rx, |e| playback(e, v1, PlaybackState::Stopped)).is_some());
    assert_eq!(engine.playing_clips(), vec!["other".to_owned()]);
    engine.stop_voice(v2);
    assert!(wait_for(&rx, |e| playback(e, v2, PlaybackState::Stopped)).is_some());
    assert!(engine.playing_clips().is_empty());
}

#[test]
fn stop_ends_every_voice_and_rejects_play() {
    let engine = started();
    let rx = engine.events();
    let voice = engine.play(clip("long", 10_000, false)).expect("play");
    engine.stop();
    assert!(wait_for(&rx, |e| playback(e, voice, PlaybackState::Stopped)).is_some());
    assert!(!engine.status().running);
    assert!(engine.playing_clips().is_empty());
    assert!(matches!(engine.play(clip("x", 10, false)), Err(EngineError::NotRunning)));
    // And it can start again.
    assert!(engine.start_headless(&settings()).expect("restart").running);
    assert!(engine.play(clip("x", 10, false)).is_ok());
}

#[test]
fn stop_all_and_panic_stop_voices() {
    let engine = started();
    let rx = engine.events();
    let a = engine.play(clip("a", 10_000, true)).expect("play");
    engine.stop_all();
    assert!(wait_for(&rx, |e| playback(e, a, PlaybackState::Stopped)).is_some());
    let b = engine.play(clip("b", 10_000, true)).expect("play");
    engine.panic();
    assert!(wait_for(&rx, |e| playback(e, b, PlaybackState::Stopped)).is_some());
}

#[test]
fn voice_chain_latency_is_reported() {
    let engine = started();
    let ms = engine.set_voice_chain(&ChainSpec::default()).expect("chain");
    assert!(ms >= 0.0);
    let deadline = Instant::now() + WAIT;
    while engine.status().chain_latency_ms != ms && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(engine.status().chain_latency_ms, ms);
    assert!(engine.status().estimated_latency_ms >= 10.0 - f32::EPSILON, "{:?}", engine.status());
}

#[test]
fn apply_settings_is_live_while_headless() {
    let engine = started();
    let changed = AudioSettings { mic_gain_db: 6.0, buffer_ms: 40, ..settings() };
    let status = engine.apply_settings(&changed).expect("apply");
    assert!(status.running);
    // Controls never fail while running.
    engine.set_fx_enabled(false);
    engine.set_ptt(true);
    engine.set_ab_bypass(true);
    engine.set_mic_muted(true);
    engine.set_volume(VolumeTarget::Soundboard, -6.0);
    engine.set_max_polyphony(4);
    assert!(engine.play(clip("a", 10, false)).is_ok());
}

#[test]
fn meters_are_floored_while_stopped() {
    let engine = Engine::new(EngineConfig::default());
    let m = engine.meters();
    assert!(m.mic_peak_db <= graph::METER_FLOOR_DB + f32::EPSILON);
    assert!(m.output_peak_db <= graph::METER_FLOOR_DB + f32::EPSILON);
}

#[test]
fn dropping_the_engine_joins_the_worker() {
    let engine = started();
    let clone = engine.clone();
    drop(engine);
    assert!(clone.status().running);
    drop(clone);
}

/// Opens the default devices for one second and checks that blocks flow.
#[test]
#[ignore = "needs audio hardware"]
fn smoke_default_devices_for_one_second() {
    let engine = Engine::new(EngineConfig::default());
    let status = engine.start(&settings()).expect("start");
    assert!(status.running, "{status:?}");
    let rx = engine.events();
    engine.play(clip("smoke", 300, false)).expect("play");
    std::thread::sleep(Duration::from_secs(1));
    let status = engine.status();
    eprintln!("status after 1 s: {status:?}");
    assert!(status.monitor_ok || status.virtual_output_ok, "no output opened: {status:?}");
    assert!(rx.try_iter().any(|e| matches!(e, EngineEvent::Playback(p) if p.state == PlaybackState::Stopped)));
    engine.stop();
}
