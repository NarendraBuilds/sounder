//! Hardware-free tests of the DSP graph.

use std::sync::Arc;

use sounder_dsp::VoiceChain;
use sounder_dsp::util::db_to_gain;
use sounder_model::{ChainSpec, GateMode, OverlapPolicy, PlaybackState, deck::VolumeTarget};

use super::*;
use crate::Route;

const N: usize = 480;

fn test_settings() -> GraphSettings {
    GraphSettings {
        noise_suppression: false,
        mic_gain_db: 0.0,
        gate_mode: GateMode::AlwaysOpen,
        gate_release_ms: 0,
        monitor_clips: true,
        monitor_voice: false,
        monitor_volume_db: 0.0,
        soundboard_volume_db: 0.0,
        voice_volume_db: 0.0,
        mic_muted: false,
        ducking_enabled: false,
        ..GraphSettings::default()
    }
}

fn graph_with(settings: GraphSettings) -> (AudioGraph, GraphChannels) {
    AudioGraph::new(GraphConfig::default(), &settings)
}

fn graph() -> (AudioGraph, GraphChannels) {
    graph_with(test_settings())
}

/// Run one 480-sample block; returns (virtual, monitor).
fn step(g: &mut AudioGraph, mic: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut virt = vec![0.0; N];
    let mut mon = vec![0.0; N];
    g.process_block(mic, &mut virt, &mut mon);
    (virt, mon)
}

fn run(g: &mut AudioGraph, mic: &[f32], blocks: usize) -> (Vec<f32>, Vec<f32>) {
    let mut last = (vec![0.0; N], vec![0.0; N]);
    for _ in 0..blocks {
        last = step(g, mic);
    }
    last
}

fn dc(len: usize, v: f32) -> Arc<[f32]> {
    Arc::from(vec![v; len])
}

fn sine(len: usize, amp: f32) -> Vec<f32> {
    (0..len).map(|i| amp * (i as f32 * 2.0 * std::f32::consts::PI * 1000.0 / 48_000.0).sin()).collect()
}

fn voice(id: u64, samples: Arc<[f32]>, overlap: OverlapPolicy, route: Route) -> VoiceStart {
    VoiceStart { voice_id: id, samples, gain_db: 0.0, looped: false, overlap, route, apply_fx: false }
}

fn mixed(id: u64, samples: Arc<[f32]>) -> VoiceStart {
    voice(id, samples, OverlapPolicy::Overlap, Route::Mixed)
}

fn peak(buf: &[f32]) -> f32 {
    buf.iter().fold(0.0f32, |m, x| m.max(x.abs()))
}

fn mean(buf: &[f32]) -> f32 {
    buf.iter().sum::<f32>() / buf.len() as f32
}

fn events(ch: &mut GraphChannels) -> Vec<GraphEvent> {
    let mut out = Vec::new();
    while let Ok(ev) = ch.events.pop() {
        out.push(ev);
    }
    out
}

fn states(evs: &[GraphEvent], id: u64) -> Vec<PlaybackState> {
    evs.iter()
        .filter_map(|e| match *e {
            GraphEvent::Voice { voice_id, state, .. } if voice_id == id => Some(state),
            _ => None,
        })
        .collect()
}

fn stopped(evs: &[GraphEvent], id: u64) -> bool {
    states(evs, id).contains(&PlaybackState::Stopped)
}

fn half_gain_chain() -> Box<VoiceChain> {
    let spec = ChainSpec { output_gain_db: -6.0206, ..ChainSpec::default() };
    Box::new(VoiceChain::build(&spec, 48_000, N).expect("chain builds"))
}

#[test]
fn ptt_gate_blocks_voice_until_held() {
    let (mut g, _ch) = graph_with(GraphSettings { gate_mode: GateMode::SounderPtt, ..test_settings() });
    let mic = vec![0.25; N];
    let (virt, _) = run(&mut g, &mic, 10);
    assert!(peak(&virt) < 1e-4, "closed gate leaks {}", peak(&virt));
    assert!(!g.meters().gate_open);
    g.set_ptt(true);
    let (virt, _) = run(&mut g, &mic, 10);
    assert!((mean(&virt) - 0.25).abs() < 0.01, "open gate level {}", mean(&virt));
    assert!(g.meters().gate_open);
    g.set_ptt(false);
    let (virt, _) = run(&mut g, &mic, 30);
    assert!(peak(&virt) < 1e-4);
}

#[test]
fn always_open_gate_passes_voice() {
    let (mut g, _ch) = graph();
    let (virt, _) = run(&mut g, &[0.25; N], 10);
    assert!((mean(&virt) - 0.25).abs() < 0.01);
    assert!(g.meters().gate_open);
}

#[test]
fn soundboard_is_never_gated() {
    let (mut g, _ch) = graph_with(GraphSettings { gate_mode: GateMode::SounderPtt, ..test_settings() });
    g.play(mixed(1, dc(48_000, 0.3)));
    let (virt, _) = run(&mut g, &[0.0; N], 5);
    assert!((mean(&virt) - 0.3).abs() < 0.01);
}

#[test]
fn mute_silences_voice_but_meters_raw_mic() {
    let (mut g, _ch) = graph();
    let mic = vec![0.25; N];
    run(&mut g, &mic, 5);
    g.set_mic_muted(true);
    let (virt, _) = run(&mut g, &mic, 5);
    assert!(peak(&virt) < 1e-6);
    assert!(g.meters().mic_rms_db > -15.0, "raw mic still metered");
    g.set_mic_muted(false);
    let (virt, _) = run(&mut g, &mic, 5);
    assert!((mean(&virt) - 0.25).abs() < 0.01);
}

#[test]
fn fx_on_off_and_ab_bypass() {
    let (mut g, mut ch) = graph();
    let mic = vec![0.4; N];
    assert!(g.set_chain(half_gain_chain()));
    g.set_fx_enabled(true);
    let (virt, _) = run(&mut g, &mic, 10);
    assert!((mean(&virt) - 0.2).abs() < 0.005, "fx on: {}", mean(&virt));

    g.set_ab_bypass(true);
    let (virt, _) = run(&mut g, &mic, 10);
    assert!((mean(&virt) - 0.4).abs() < 0.005, "A/B bypass: {}", mean(&virt));
    g.set_ab_bypass(false);
    let (virt, _) = run(&mut g, &mic, 10);
    assert!((mean(&virt) - 0.2).abs() < 0.005);

    g.set_fx_enabled(false);
    let (virt, _) = run(&mut g, &mic, 10);
    assert!((mean(&virt) - 0.4).abs() < 0.005, "fx off: {}", mean(&virt));
    // The replaced passthrough chain went to the garbage ring.
    assert!(matches!(ch.garbage.pop(), Ok(Garbage::Chain(_))));
}

#[test]
fn fx_toggle_is_crossfaded() {
    let (mut g, _ch) = graph();
    let mic = vec![0.4; N];
    g.set_chain(half_gain_chain());
    run(&mut g, &mic, 5);
    g.set_fx_enabled(false);
    let (virt, _) = step(&mut g, &mic);
    let max_delta = virt.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(max_delta < 0.2 / 100.0, "fx toggle step {max_delta}");
}

#[test]
fn clips_with_voice_fx_go_through_the_chain() {
    let (mut g, _ch) = graph();
    g.set_chain(half_gain_chain());
    let mut v = mixed(1, dc(48_000, 0.5));
    v.apply_fx = true;
    g.play(v);
    let (virt, mon) = run(&mut g, &[0.0; N], 10);
    assert!((mean(&virt) - 0.25).abs() < 0.005, "fx clip in virtual mic: {}", mean(&virt));
    assert!((mean(&mon) - 0.5).abs() < 0.005, "monitor hears the clip itself: {}", mean(&mon));
}

#[test]
fn ducking_lowers_voice_while_clip_plays() {
    let (mut g, _ch) = graph_with(GraphSettings { ducking_enabled: true, ducking_db: 12.0, ..test_settings() });
    let mic = vec![0.4; N];
    run(&mut g, &mic, 5);
    g.play(mixed(1, dc(48_000 * 5, 0.0)));
    let (virt, _) = run(&mut g, &mic, 20);
    let expected = 0.4 * db_to_gain(-12.0);
    assert!((mean(&virt) - expected).abs() < 0.01, "ducked {} vs {expected}", mean(&virt));
    g.stop_all();
    let (virt, _) = run(&mut g, &mic, 300);
    assert!((mean(&virt) - 0.4).abs() < 0.01, "released {}", mean(&virt));
}

#[test]
fn ducking_off_leaves_voice_alone() {
    let (mut g, _ch) = graph();
    g.play(mixed(1, dc(48_000, 0.0)));
    let (virt, _) = run(&mut g, &[0.4; N], 20);
    assert!((mean(&virt) - 0.4).abs() < 0.005);
}

#[test]
fn polyphony_limit_steals_oldest_voice() {
    let (mut g, mut ch) = graph_with(test_settings());
    g.set_max_polyphony(2);
    for id in 1..=3 {
        g.play(mixed(id, dc(48_000 * 10, 0.1)));
        step(&mut g, &[0.0; N]);
    }
    run(&mut g, &[0.0; N], 3);
    let evs = events(&mut ch);
    assert!(stopped(&evs, 1), "oldest voice stolen");
    assert!(!stopped(&evs, 2) && !stopped(&evs, 3));
    assert_eq!(g.voice_count(), 2);
    g.set_max_polyphony(1);
    run(&mut g, &[0.0; N], 3);
    let evs = events(&mut ch);
    assert!(stopped(&evs, 2) && !stopped(&evs, 3));
    assert_eq!(g.voice_count(), 1);
}

#[test]
fn stop_others_stops_same_route_only() {
    let (mut g, mut ch) = graph();
    g.play(mixed(1, dc(48_000 * 10, 0.1)));
    g.play(voice(2, dc(48_000 * 10, 0.1), OverlapPolicy::Overlap, Route::MonitorOnly));
    run(&mut g, &[0.0; N], 2);
    g.play(voice(3, dc(48_000 * 10, 0.2), OverlapPolicy::StopOthers, Route::Mixed));
    let (virt, _) = run(&mut g, &[0.0; N], 4);
    let evs = events(&mut ch);
    assert!(stopped(&evs, 1));
    assert!(!stopped(&evs, 2), "preview untouched");
    assert_eq!(states(&evs, 3), vec![PlaybackState::Playing]);
    assert!((mean(&virt) - 0.2).abs() < 0.005);
}

#[test]
fn queue_waits_for_current_clips() {
    let (mut g, mut ch) = graph();
    g.play(mixed(1, dc(N * 3, 0.1)));
    g.play(voice(2, dc(N * 3, 0.2), OverlapPolicy::Queue, Route::Mixed));
    step(&mut g, &[0.0; N]);
    let evs = events(&mut ch);
    assert_eq!(states(&evs, 2), vec![PlaybackState::Queued]);
    assert_eq!(g.queued_count(), 1);
    run(&mut g, &[0.0; N], 4);
    let evs = events(&mut ch);
    let order: Vec<(u64, PlaybackState)> = evs
        .iter()
        .filter_map(|e| match *e {
            GraphEvent::Voice { voice_id, state, pos_ms: 0, .. } if state == PlaybackState::Playing => Some((voice_id, state)),
            GraphEvent::Voice { voice_id, state: PlaybackState::Stopped, .. } => Some((voice_id, PlaybackState::Stopped)),
            _ => None,
        })
        .collect();
    assert_eq!(order, vec![(1, PlaybackState::Stopped), (2, PlaybackState::Playing)]);
    assert_eq!(g.queued_count(), 0);
}

#[test]
fn queue_starts_immediately_when_idle() {
    let (mut g, mut ch) = graph();
    g.play(voice(7, dc(N, 0.1), OverlapPolicy::Queue, Route::Mixed));
    step(&mut g, &[0.0; N]);
    assert_eq!(states(&events(&mut ch), 7)[0], PlaybackState::Playing);
}

#[test]
fn looped_voice_repeats_until_stopped() {
    let (mut g, mut ch) = graph();
    let mut v = mixed(1, dc(100, 0.3));
    v.looped = true;
    g.play(v);
    let (virt, _) = run(&mut g, &[0.0; N], 20);
    assert!((mean(&virt) - 0.3).abs() < 0.005);
    assert!(!stopped(&events(&mut ch), 1));
    g.stop_voice(1);
    // 10 ms stop fade + the limiter's 1.5 ms lookahead spill into the second block; the third is silent.
    let (virt, _) = run(&mut g, &[0.0; N], 3);
    assert!(peak(&virt) < 1e-6);
    assert!(stopped(&events(&mut ch), 1));
    assert_eq!(g.voice_count(), 0);
}

#[test]
fn clip_ends_with_stopped_event_and_garbage() {
    let (mut g, mut ch) = graph();
    let samples = dc(N * 2, 0.1);
    g.play(mixed(1, Arc::clone(&samples)));
    run(&mut g, &[0.0; N], 4);
    let evs = events(&mut ch);
    assert_eq!(states(&evs, 1), vec![PlaybackState::Playing, PlaybackState::Stopped]);
    assert!(evs.contains(&GraphEvent::ClipsActive(true)));
    assert!(evs.contains(&GraphEvent::ClipsActive(false)));
    while let Ok(g) = ch.garbage.pop() {
        drop(g);
    }
    assert_eq!(Arc::strong_count(&samples), 1, "graph released the clip buffer");
}

#[test]
fn progress_events_every_250ms() {
    let (mut g, mut ch) = graph();
    g.play(mixed(1, dc(48_000, 0.1)));
    run(&mut g, &[0.0; N], 110);
    let progress: Vec<u32> = events(&mut ch)
        .iter()
        .filter_map(|e| match *e {
            GraphEvent::Voice { state: PlaybackState::Playing, pos_ms, dur_ms, .. } => {
                assert_eq!(dur_ms, 1000);
                Some(pos_ms)
            }
            _ => None,
        })
        .collect();
    assert_eq!(progress, vec![0, 250, 500, 750]);
}

#[test]
fn stop_all_clears_voices_and_queue() {
    let (mut g, mut ch) = graph();
    g.play(mixed(1, dc(48_000, 0.1)));
    g.play(mixed(2, dc(48_000, 0.1)));
    g.play(voice(3, dc(48_000, 0.1), OverlapPolicy::Queue, Route::Mixed));
    step(&mut g, &[0.0; N]);
    g.stop_all();
    // Stop fade + limiter lookahead end inside the second block; the third is silent.
    let (virt, _) = run(&mut g, &[0.0; N], 3);
    let evs = events(&mut ch);
    assert!(stopped(&evs, 1) && stopped(&evs, 2) && stopped(&evs, 3));
    assert_eq!(g.voice_count(), 0);
    assert_eq!(g.queued_count(), 0);
    assert!(peak(&virt) < 1e-6);
}

#[test]
fn panic_stops_everything_bypasses_fx_and_mutes_soundboard_until_the_next_play() {
    let sb_db = -6.0;
    let (mut g, mut ch) = graph_with(GraphSettings { soundboard_volume_db: sb_db, ..test_settings() });
    let mic = vec![0.4; N];
    g.set_chain(half_gain_chain());
    g.play(mixed(1, dc(48_000, 0.2)));
    g.play(voice(2, dc(48_000, 0.2), OverlapPolicy::Queue, Route::Mixed));
    run(&mut g, &mic, 5);
    g.panic();
    let (virt, _) = step(&mut g, &mic);
    assert_eq!(g.voice_count(), 0, "panic fade fits in one block");
    assert!(!g.fx_enabled());
    assert!(g.soundboard_muted());
    assert!((mean(&virt[200..]) - 0.4).abs() < 0.01, "voice continues dry: {}", mean(&virt[200..]));
    let evs = events(&mut ch);
    assert!(stopped(&evs, 1) && stopped(&evs, 2));

    // A monitor-only preview does not lift the mute.
    g.play(voice(3, dc(4_800, 0.2), OverlapPolicy::Overlap, Route::MonitorOnly));
    run(&mut g, &[0.0; N], 3);
    assert!(g.soundboard_muted());

    // The next clip played to the virtual mic is heard, at the configured soundboard volume.
    g.play(mixed(4, dc(48_000, 0.2)));
    assert!(!g.soundboard_muted());
    let (virt, _) = run(&mut g, &[0.0; N], 3);
    let want = 0.2 * db_to_gain(sb_db);
    assert!((mean(&virt) - want).abs() < 0.005, "clip after panic: {} (want {want})", mean(&virt));
}

#[test]
fn soundboard_volume_still_lifts_a_panic_mute() {
    let (mut g, _ch) = graph();
    g.panic();
    assert!(g.soundboard_muted());
    g.set_volume(VolumeTarget::Soundboard, 0.0);
    assert!(!g.soundboard_muted());
}

#[test]
fn audition_engages_the_chain_while_fx_are_off() {
    let (mut g, _ch) = graph();
    let mic = vec![0.4; N];
    g.set_chain(half_gain_chain());
    g.set_fx_enabled(false);
    let (virt, _) = run(&mut g, &mic, 10);
    assert!((mean(&virt) - 0.4).abs() < 0.005, "fx off: {}", mean(&virt));

    g.set_fx_audition(true);
    let (virt, _) = run(&mut g, &mic, 10);
    assert!((mean(&virt) - 0.2).abs() < 0.005, "auditioning: {}", mean(&virt));
    assert!(!g.fx_enabled(), "audition leaves the FX setting alone");

    // A/B compare still bypasses the auditioned chain.
    g.set_ab_bypass(true);
    let (virt, _) = run(&mut g, &mic, 10);
    assert!((mean(&virt) - 0.4).abs() < 0.005, "A/B while auditioning: {}", mean(&virt));
    g.set_ab_bypass(false);

    // Ending the audition returns to the FX setting (off → dry; on → still wet).
    g.set_fx_audition(false);
    let (virt, _) = run(&mut g, &mic, 10);
    assert!((mean(&virt) - 0.4).abs() < 0.005, "audition over, fx off: {}", mean(&virt));
    g.set_fx_enabled(true);
    g.set_fx_audition(true);
    run(&mut g, &mic, 5);
    g.set_fx_audition(false);
    let (virt, _) = run(&mut g, &mic, 10);
    assert!((mean(&virt) - 0.2).abs() < 0.005, "audition over, fx on: {}", mean(&virt));
}

#[test]
fn panic_ends_an_audition() {
    let (mut g, _ch) = graph();
    let mic = vec![0.4; N];
    g.set_chain(half_gain_chain());
    g.set_fx_enabled(false);
    g.set_fx_audition(true);
    run(&mut g, &mic, 10);
    g.panic();
    assert!(!g.fx_auditioning());
    let (virt, _) = step(&mut g, &mic);
    assert!((mean(&virt[200..]) - 0.4).abs() < 0.01, "voice is dry after panic: {}", mean(&virt[200..]));
}

fn max_step(buf: &[f32]) -> f32 {
    buf.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

#[test]
fn fades_are_click_free() {
    let (mut g, _ch) = graph();
    let level = 0.5;
    g.play(mixed(1, dc(48_000 * 10, level)));
    let (first, _) = step(&mut g, &[0.0; N]);
    let fade_in = sounder_dsp::util::ms_to_samples(FADE_IN_MS, 48_000) as f32;
    assert!(max_step(&first) <= level / fade_in * 1.05, "fade-in step {}", max_step(&first));
    run(&mut g, &[0.0; N], 3);
    g.stop_voice(1);
    let mut out = Vec::new();
    for _ in 0..3 {
        out.extend(step(&mut g, &[0.0; N]).0);
    }
    let fade_out = sounder_dsp::util::ms_to_samples(STOP_FADE_MS, 48_000) as f32;
    assert!(max_step(&out) <= level / fade_out * 1.05, "fade-out step {}", max_step(&out));
    assert!(peak(&out[out.len() - N..]) < 1e-6);

    // Stealing uses a (shorter) fade too.
    let (mut g, _ch) = graph();
    g.set_max_polyphony(1);
    g.play(mixed(1, dc(48_000 * 10, level)));
    run(&mut g, &[0.0; N], 3);
    g.play(mixed(2, dc(48_000 * 10, 0.0)));
    let (virt, _) = step(&mut g, &[0.0; N]);
    let steal = sounder_dsp::util::ms_to_samples(STEAL_FADE_MS, 48_000) as f32;
    assert!(max_step(&virt) <= level / steal * 1.05, "steal step {}", max_step(&virt));
}

#[test]
fn monitor_only_never_reaches_virtual_mic() {
    let (mut g, mut ch) = graph_with(GraphSettings { monitor_clips: false, ..test_settings() });
    g.play(voice(1, dc(48_000, 0.6), OverlapPolicy::Overlap, Route::MonitorOnly));
    for _ in 0..20 {
        let (virt, mon) = step(&mut g, &[0.0; N]);
        assert_eq!(peak(&virt), 0.0);
        assert!(peak(&mon) <= db_to_gain(MONITOR_CEILING_DB) + 1e-4);
    }
    let (_, mon) = step(&mut g, &[0.0; N]);
    assert!((mean(&mon) - 0.6).abs() < 0.01, "preview heard: {}", mean(&mon));
    assert!(!events(&mut ch).iter().any(|e| matches!(e, GraphEvent::ClipsActive(_))), "previews don't count as clips");
}

#[test]
fn monitor_mix_follows_flags() {
    let (mut g, _ch) = graph_with(GraphSettings { monitor_clips: false, monitor_voice: false, ..test_settings() });
    g.play(mixed(1, dc(48_000 * 5, 0.2)));
    let (_, mon) = run(&mut g, &[0.3; N], 10);
    assert!(peak(&mon) < 1e-6);
    g.apply_settings(&GraphSettings { monitor_clips: true, monitor_voice: false, ..test_settings() });
    let (_, mon) = run(&mut g, &[0.3; N], 10);
    assert!((mean(&mon) - 0.2).abs() < 0.005);
    g.apply_settings(&GraphSettings { monitor_clips: true, monitor_voice: true, ..test_settings() });
    let (_, mon) = run(&mut g, &[0.3; N], 10);
    assert!((mean(&mon) - 0.5).abs() < 0.005);
    g.set_volume(VolumeTarget::Monitor, -6.0206);
    let (_, mon) = run(&mut g, &[0.3; N], 10);
    assert!((mean(&mon) - 0.25).abs() < 0.005);
}

#[test]
fn limiter_holds_ceiling_with_eight_loud_voices() {
    let (mut g, _ch) = graph();
    for id in 0..8 {
        let mut v = mixed(id, dc(48_000 * 2, 0.9));
        v.gain_db = 6.0;
        g.play(v);
    }
    let ceiling = db_to_gain(-1.0);
    let mut out_peak = 0.0f32;
    for _ in 0..50 {
        let (virt, mon) = step(&mut g, &[0.9; N]);
        out_peak = out_peak.max(peak(&virt));
        assert!(peak(&mon) <= db_to_gain(MONITOR_CEILING_DB) + 1e-4);
    }
    assert!(out_peak <= ceiling + 1e-4, "peak {out_peak} > ceiling {ceiling}");
    assert!(out_peak > ceiling * 0.9);

    g.apply_settings(&GraphSettings { allow_loud_clips: true, ..test_settings() });
    let mut loud_peak = 0.0f32;
    for _ in 0..50 {
        loud_peak = loud_peak.max(peak(&step(&mut g, &[0.9; N]).0));
    }
    assert!(loud_peak <= db_to_gain(LOUD_CEILING_DB) + 1e-4, "allow_loud still limited: {loud_peak}");
    assert!(loud_peak > ceiling + 0.01, "allow_loud raises the ceiling: {loud_peak}");
}

#[test]
fn ceiling_setting_is_clamped() {
    let s = GraphSettings { limiter_ceiling_db: 6.0, ..test_settings() };
    assert_eq!(s.effective_ceiling_db(), LOUD_CEILING_DB);
    let s = GraphSettings { limiter_ceiling_db: f32::NAN, ..test_settings() };
    assert_eq!(s.effective_ceiling_db(), sounder_model::DEFAULT_LIMITER_CEILING_DB);
    let s = GraphSettings { limiter_ceiling_db: -3.0, allow_loud_clips: true, ..test_settings() };
    assert_eq!(s.effective_ceiling_db(), LOUD_CEILING_DB);
}

#[test]
fn chain_swaps_never_produce_nan() {
    let (mut g, mut ch) = graph();
    let mut mic = sine(N, 0.5);
    mic[17] = f32::NAN;
    mic[18] = f32::INFINITY;
    g.play(mixed(1, dc(48_000 * 10, 0.2)));
    for i in 0..60 {
        let spec = ChainSpec { output_gain_db: if i % 2 == 0 { -6.0 } else { 3.0 }, wet: 0.7, ..ChainSpec::default() };
        let chain = VoiceChain::build(&spec, 48_000, N).expect("chain builds");
        assert!(g.set_chain(Box::new(chain)));
        if i % 7 == 0 {
            g.set_fx_enabled(i % 14 == 0);
        }
        let (virt, mon) = step(&mut g, &mic);
        assert!(virt.iter().chain(mon.iter()).all(|x| x.is_finite()));
        assert!(peak(&virt) <= db_to_gain(-1.0) + 1e-4);
        while ch.garbage.pop().is_ok() {}
    }
}

#[test]
fn mismatched_chain_is_rejected() {
    let (mut g, mut ch) = graph();
    assert!(!g.set_chain(Box::new(VoiceChain::passthrough(44_100, N))));
    assert!(!g.set_chain(Box::new(VoiceChain::passthrough(48_000, N / 2))));
    assert!(matches!(ch.garbage.pop(), Ok(Garbage::Chain(_))));
}

#[test]
fn meters_report_levels() {
    let (mut g, _ch) = graph();
    let mic = sine(N, 0.5);
    run(&mut g, &mic, 100);
    let m = g.meters();
    assert!((m.mic_peak_db - (-6.02)).abs() < 0.3, "mic peak {}", m.mic_peak_db);
    assert!((m.mic_rms_db - (-9.03)).abs() < 0.3, "mic rms {}", m.mic_rms_db);
    assert!((m.output_peak_db - (-6.02)).abs() < 0.3, "out peak {}", m.output_peak_db);
    assert!(m.gate_open);
    assert_eq!(m.active_clips, 0);
    assert!(m.dsp_load.is_finite() && m.dsp_load >= 0.0);
    g.play(mixed(1, dc(48_000, 0.1)));
    g.play(mixed(2, dc(48_000, 0.1)));
    step(&mut g, &mic);
    assert_eq!(g.meters().active_clips, 2);
    let (mut silent, _ch) = graph();
    run(&mut silent, &[0.0; N], 5);
    assert_eq!(silent.meters().mic_rms_db, METER_FLOOR_DB);
}

#[test]
fn volumes_apply_and_mute_floor() {
    let (mut g, _ch) = graph();
    g.play(mixed(1, dc(48_000 * 5, 0.4)));
    g.set_volume(VolumeTarget::Soundboard, -6.0206);
    let (virt, _) = run(&mut g, &[0.0; N], 5);
    assert!((mean(&virt) - 0.2).abs() < 0.005);
    g.set_volume(VolumeTarget::Soundboard, -120.0);
    g.set_volume(VolumeTarget::Voice, f32::NAN);
    let (virt, _) = run(&mut g, &[0.3; N], 5);
    assert!((mean(&virt) - 0.3).abs() < 0.005, "NaN volume = unity, muted soundboard");
    assert_eq!(volume_gain(-100.0), 0.0);
    assert!((volume_gain(40.0) - db_to_gain(MAX_VOLUME_DB)).abs() < 1e-6);
}

#[test]
fn reset_voices_stops_immediately() {
    let (mut g, mut ch) = graph();
    g.play(mixed(1, dc(48_000, 0.1)));
    g.play(voice(2, dc(48_000, 0.1), OverlapPolicy::Queue, Route::Mixed));
    step(&mut g, &[0.0; N]);
    g.reset_voices();
    let evs = events(&mut ch);
    assert!(stopped(&evs, 1) && stopped(&evs, 2));
    assert_eq!(evs.last(), Some(&GraphEvent::ClipsActive(false)));
    assert_eq!(g.voice_count(), 0);
}

#[test]
fn uneven_buffers_are_handled() {
    let (mut g, _ch) = graph();
    let mut virt = vec![1.0; 1000];
    let mut mon = vec![1.0; 10];
    g.process_block(&[0.25; 7], &mut virt, &mut mon);
    assert!(virt.iter().all(|x| x.is_finite()));
    assert!(virt[500..].iter().all(|&x| x == 0.0), "mic padded with silence");
    let mut empty: [f32; 0] = [];
    g.process_block(&[], &mut empty, &mut mon);
}

#[test]
fn empty_clip_stops_immediately() {
    let (mut g, mut ch) = graph();
    g.play(mixed(1, Arc::from(Vec::<f32>::new())));
    assert_eq!(states(&events(&mut ch), 1), vec![PlaybackState::Stopped]);
}

#[test]
fn voice_activity_gate_follows_level() {
    let (mut g, _ch) = graph_with(GraphSettings { gate_mode: GateMode::VoiceActivity, vad_threshold_db: -40.0, ..test_settings() });
    let (virt, _) = run(&mut g, &sine(N, 0.001), 50);
    assert!(peak(&virt) < 1e-4, "quiet input stays gated");
    let (virt, _) = run(&mut g, &sine(N, 0.3), 20);
    assert!(peak(&virt) > 0.2, "loud input opens the gate");
}

#[test]
fn noise_suppression_reduces_noise() {
    let (mut g, _ch) = graph_with(GraphSettings { noise_suppression: true, ..test_settings() });
    let mut seed = 12345u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
    };
    let mut energy = 0.0f32;
    for _ in 0..300 {
        let mic: Vec<f32> = (0..N).map(|_| 0.1 * noise()).collect();
        let (virt, _) = step(&mut g, &mic);
        energy = virt.iter().map(|x| x * x).sum::<f32>() / N as f32;
    }
    let input_energy = 0.1f32 * 0.1 / 12.0;
    assert!(energy < input_energy * 0.25, "noise reduced by at least 6 dB");
}

#[test]
fn limiter_reports_gain_reduction() {
    let (mut g, _ch) = graph();
    g.play(mixed(1, dc(48_000, 0.9)));
    let mut v = mixed(2, dc(48_000, 0.9));
    v.gain_db = 6.0;
    g.play(v);
    run(&mut g, &[0.0; N], 20);
    assert!(g.meters().limiter_reduction_db > 3.0);
}
