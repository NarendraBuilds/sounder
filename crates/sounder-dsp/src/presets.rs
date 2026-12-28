//! Built-in voice presets (PRD FR-2.1). IDs are stable: settings and hotkeys reference them.
//!
//! Latency budget: every preset uses at most one STFT block (pitch/formant/auto-tune, 1023
//! samples ≈ 21.3 ms at 48 kHz) plus at most one oversampled distortion (15 samples), so no preset
//! exceeds ≈ 21.6 ms. Presets without pitch processing add no latency (or 0.3 ms with
//! distortion). Output gains are calibrated so a speech-level input comes out at the same
//! loudness: a speech-like signal at about −30 LUFS leaves every preset within ±0.5 dB (checked
//! by the `every_preset_keeps_speech_level_roughly_constant` integration test).

use sounder_model::{CarrierKind, ChainSpec, DistortionKind, EffectSpec, EqBand, FilterKind, Preset, Scale};

/// IDs of the built-in presets, in display order. `p_female_natural` is the default preset.
pub const BUILTIN_PRESET_IDS: &[&str] = &[
    "p_female_natural",
    "p_female_bright",
    "p_male_deep",
    "p_child",
    "p_bass_earthquake",
    "p_robot",
    "p_radio",
    "p_telephone",
    "p_megaphone",
    "p_demon",
    "p_helium",
    "p_alien",
    "p_echo",
    "p_cave",
    "p_stadium",
    "p_autotune",
    "p_ghost",
    "p_old_radio_crunch",
];

/// The default preset id.
pub const DEFAULT_PRESET_ID: &str = "p_female_natural";

fn pitch(semitones: f32, formant_percent: Option<f32>) -> EffectSpec {
    EffectSpec::PitchShift { semitones, formant_percent }
}

fn band(kind: FilterKind, hz: f32, q: f32, gain_db: f32) -> EqBand {
    EqBand { kind, hz, q, gain_db }
}

fn eq(bands: Vec<EqBand>) -> EffectSpec {
    EffectSpec::Eq { bands }
}

fn filter(kind: FilterKind, hz: f32, q: f32, gain_db: f32) -> EffectSpec {
    EffectSpec::Filter { kind, hz, q, gain_db }
}

fn comp(threshold_db: f32, ratio: f32, attack_ms: f32, release_ms: f32, makeup_db: f32) -> EffectSpec {
    EffectSpec::Compressor { threshold_db, ratio, attack_ms, release_ms, knee_db: 6.0, makeup_db }
}

fn dist(kind: DistortionKind, drive_db: f32, tone_hz: f32, mix: f32) -> EffectSpec {
    EffectSpec::Distortion { kind, drive_db, tone_hz, mix }
}

fn reverb(room_size: f32, damping: f32, predelay_ms: f32, mix: f32) -> EffectSpec {
    EffectSpec::Reverb { room_size, damping, predelay_ms, mix }
}

fn delay(time_ms: f32, feedback: f32, lowpass_hz: f32, mix: f32) -> EffectSpec {
    EffectSpec::Delay { time_ms, feedback, lowpass_hz, mix }
}

/// Band-limiting EQ: two 2nd-order high-passes and two low-passes (24 dB/oct skirts) plus a
/// presence peak.
fn bandlimit(low_hz: f32, high_hz: f32, peak_hz: f32, peak_db: f32) -> EffectSpec {
    use FilterKind::*;
    eq(vec![
        band(HighPass, low_hz, 0.54, 0.0),
        band(HighPass, low_hz, 1.31, 0.0),
        band(LowPass, high_hz, 0.54, 0.0),
        band(LowPass, high_hz, 1.31, 0.0),
        band(Peak, peak_hz, 1.0, peak_db),
    ])
}

/// `(name, description, emoji, chain)` of a built-in preset id.
fn definition(id: &str) -> Option<(&'static str, &'static str, &'static str, ChainSpec)> {
    use FilterKind::*;
    let chain = |effects: Vec<EffectSpec>, wet: f32, output_gain_db: f32| ChainSpec { effects, wet, output_gain_db };
    Some(match id {
        "p_female_natural" => (
            "Female (natural)",
            "Pitch up 5 semitones with formants raised 15% so it sounds natural, not like a chipmunk.",
            "👩",
            chain(
                vec![
                    pitch(5.0, Some(15.0)),
                    eq(vec![band(HighPass, 90.0, 0.707, 0.0), band(Peak, 3000.0, 1.0, 2.0), band(HighShelf, 8000.0, 0.707, 1.5)]),
                    comp(-22.0, 2.5, 5.0, 80.0, 2.0),
                ],
                1.0,
                -2.0,
            ),
        ),
        "p_female_bright" => (
            "Female (bright)",
            "A higher, airier female voice: +6 semitones, formants +18%, extra presence and sparkle.",
            "✨",
            chain(
                vec![
                    pitch(6.0, Some(18.0)),
                    eq(vec![band(HighPass, 120.0, 0.707, 0.0), band(Peak, 4500.0, 1.0, 3.0), band(HighShelf, 9000.0, 0.707, 3.0)]),
                    EffectSpec::Chorus { rate_hz: 0.6, depth_ms: 2.0, delay_ms: 12.0, voices: 2, mix: 0.15 },
                    comp(-22.0, 2.5, 5.0, 80.0, 1.0),
                ],
                1.0,
                0.0,
            ),
        ),
        "p_male_deep" => (
            "Male / Deep",
            "Pitch down 4 semitones, formants lowered 10% and a warm low-shelf boost.",
            "🧔",
            chain(
                vec![
                    pitch(-4.0, Some(-10.0)),
                    eq(vec![band(LowShelf, 180.0, 0.707, 4.0), band(Peak, 3200.0, 1.0, -1.5), band(HighPass, 50.0, 0.707, 0.0)]),
                    comp(-22.0, 3.0, 5.0, 100.0, 1.0),
                ],
                1.0,
                0.0,
            ),
        ),
        "p_child" => (
            "Child",
            "Pitch up 8 semitones with formants raised 25% and the low end cut at 150 Hz.",
            "🧒",
            chain(
                vec![
                    pitch(8.0, Some(25.0)),
                    filter(HighPass, 150.0, 0.707, 0.0),
                    filter(Peak, 2500.0, 1.0, 2.0),
                    comp(-22.0, 2.5, 5.0, 80.0, 1.0),
                ],
                1.0,
                -1.0,
            ),
        ),
        "p_bass_earthquake" => (
            "Bass / Earthquake",
            "Pitch down 8 semitones with a synthesized octave-down sub, saturation and heavy compression.",
            "🌋",
            chain(
                vec![
                    pitch(-8.0, Some(-20.0)),
                    EffectSpec::SubHarmonic { amount: 0.8, cutoff_hz: 220.0 },
                    filter(LowShelf, 100.0, 0.707, 3.0),
                    dist(DistortionKind::Soft, 9.0, 4000.0, 0.6),
                    comp(-20.0, 4.0, 5.0, 120.0, 2.0),
                ],
                1.0,
                -3.5,
            ),
        ),
        "p_robot" => (
            "Robot",
            "Channel vocoder on a buzzing 100 Hz carrier, ring modulation and a touch of bitcrush.",
            "🤖",
            chain(
                vec![
                    filter(HighPass, 100.0, 0.707, 0.0),
                    EffectSpec::Vocoder { carrier: CarrierKind::Saw, carrier_hz: 100.0, bands: 20, mix: 0.9 },
                    EffectSpec::RingMod { freq_hz: 50.0, mix: 0.35 },
                    EffectSpec::Bitcrush { bits: 10.0, downsample: 2, mix: 0.4 },
                    comp(-20.0, 3.0, 3.0, 80.0, 2.0),
                ],
                1.0,
                -0.5,
            ),
        ),
        "p_radio" => (
            "Radio / Walkie-talkie",
            "Band-passed 300–3400 Hz with a gritty drive, like a handheld radio.",
            "📻",
            chain(
                vec![
                    bandlimit(300.0, 3400.0, 1800.0, 4.0),
                    dist(DistortionKind::Soft, 14.0, 3200.0, 0.7),
                    comp(-24.0, 6.0, 2.0, 60.0, 4.0),
                ],
                1.0,
                -4.0,
            ),
        ),
        "p_telephone" => (
            "Telephone",
            "Narrow 400–3000 Hz line with a low-rate codec crunch.",
            "☎️",
            chain(
                vec![
                    bandlimit(400.0, 3000.0, 1200.0, 3.0),
                    EffectSpec::Bitcrush { bits: 8.0, downsample: 6, mix: 0.5 },
                    dist(DistortionKind::Soft, 6.0, 3000.0, 0.3),
                    comp(-24.0, 4.0, 3.0, 80.0, 4.0),
                ],
                1.0,
                -2.0,
            ),
        ),
        "p_megaphone" => (
            "Megaphone",
            "Honky mid-range horn, hard-clipped and a little room around it.",
            "📢",
            chain(
                vec![
                    bandlimit(500.0, 4500.0, 2000.0, 6.0),
                    dist(DistortionKind::Hard, 18.0, 5000.0, 0.8),
                    comp(-20.0, 4.0, 2.0, 80.0, 0.0),
                    reverb(0.3, 0.6, 5.0, 0.12),
                ],
                1.0,
                -3.0,
            ),
        ),
        "p_demon" => (
            "Demon",
            "An octave down blended with your own voice, distorted and drenched in a dark reverb.",
            "😈",
            chain(
                vec![
                    pitch(-12.0, None),
                    filter(LowShelf, 120.0, 0.707, 3.0),
                    dist(DistortionKind::Soft, 10.0, 3500.0, 0.5),
                    reverb(0.7, 0.5, 20.0, 0.3),
                ],
                0.75,
                3.0,
            ),
        ),
        "p_helium" => (
            "Helium / Chipmunk",
            "A full octave up with no formant correction — pure chipmunk.",
            "🎈",
            chain(vec![pitch(12.0, None), filter(HighPass, 120.0, 0.707, 0.0)], 1.0, 0.0),
        ),
        "p_alien" => (
            "Alien",
            "Shifted formants, a metallic ring and a swirling flanger.",
            "👽",
            chain(
                vec![
                    EffectSpec::FormantShift { percent: 35.0 },
                    EffectSpec::RingMod { freq_hz: 250.0, mix: 0.25 },
                    EffectSpec::Flanger { rate_hz: 0.3, depth_ms: 2.5, delay_ms: 1.5, feedback: 0.7, mix: 0.5 },
                    reverb(0.4, 0.5, 10.0, 0.15),
                ],
                1.0,
                2.5,
            ),
        ),
        "p_echo" => (
            "Echo",
            "A canyon echo: 320 ms repeats that darken as they fade.",
            "🏔️",
            chain(
                vec![filter(HighPass, 80.0, 0.707, 0.0), delay(320.0, 0.45, 4000.0, 0.35), reverb(0.5, 0.5, 0.0, 0.15)],
                1.0,
                3.5,
            ),
        ),
        "p_cave" => (
            "Cave",
            "Dark, dense stone reverb with a short slap from the walls.",
            "🦇",
            chain(
                vec![
                    filter(LowShelf, 200.0, 0.707, 2.0),
                    filter(LowPass, 6000.0, 0.707, 0.0),
                    delay(140.0, 0.35, 2500.0, 0.25),
                    reverb(0.85, 0.7, 30.0, 0.4),
                ],
                1.0,
                2.5,
            ),
        ),
        "p_stadium" => (
            "Stadium",
            "Huge open-air reverb with a late echo off the far stands.",
            "🏟️",
            chain(
                vec![
                    filter(HighPass, 150.0, 0.707, 0.0),
                    comp(-20.0, 3.0, 5.0, 100.0, 2.0),
                    delay(450.0, 0.3, 3000.0, 0.2),
                    reverb(0.95, 0.3, 60.0, 0.45),
                ],
                1.0,
                -2.0,
            ),
        ),
        "p_autotune" => (
            "Auto-Tune",
            "Hard pitch correction to the nearest semitone — the classic pop effect.",
            "🎤",
            chain(
                vec![
                    EffectSpec::AutoTune { key: 0, scale: Scale::Chromatic, speed: 0.9, mix: 1.0 },
                    filter(Peak, 3500.0, 1.0, 2.0),
                    comp(-22.0, 3.0, 5.0, 80.0, 1.0),
                ],
                1.0,
                0.0,
            ),
        ),
        "p_ghost" => (
            "Ghost",
            "A breathy, whispering double, slow flanging and a long, haunted reverb.",
            "👻",
            chain(
                vec![
                    filter(HighPass, 200.0, 0.707, 0.0),
                    EffectSpec::Vocoder { carrier: CarrierKind::Noise, carrier_hz: 200.0, bands: 24, mix: 0.6 },
                    EffectSpec::Flanger { rate_hz: 0.15, depth_ms: 4.0, delay_ms: 3.0, feedback: 0.5, mix: 0.4 },
                    EffectSpec::Tremolo { rate_hz: 5.0, depth: 0.25 },
                    reverb(0.9, 0.4, 40.0, 0.45),
                ],
                1.0,
                4.0,
            ),
        ),
        "p_old_radio_crunch" => (
            "Old Radio Crunch",
            "A worn-out AM set: very narrow band, crushed bits and fuzz.",
            "🗜️",
            chain(
                vec![
                    bandlimit(500.0, 2500.0, 1000.0, 4.0),
                    EffectSpec::Bitcrush { bits: 6.0, downsample: 3, mix: 0.5 },
                    dist(DistortionKind::Fuzz, 16.0, 2500.0, 0.6),
                    comp(-24.0, 5.0, 2.0, 60.0, 3.0),
                ],
                1.0,
                -3.0,
            ),
        ),
        _ => return None,
    })
}

/// The built-in preset with this id, if any.
pub fn builtin_preset(id: &str) -> Option<Preset> {
    let (name, description, emoji, chain) = definition(id)?;
    Some(Preset {
        id: id.into(),
        name: name.into(),
        description: description.into(),
        emoji: emoji.into(),
        builtin: true,
        requires_gpu: false,
        chain,
    })
}

/// The built-in presets with tuned chains. Every id in [`BUILTIN_PRESET_IDS`] appears exactly once.
pub fn builtin_presets() -> Vec<Preset> {
    BUILTIN_PRESET_IDS.iter().filter_map(|id| builtin_preset(id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VoiceChain;

    #[test]
    fn every_id_once_in_order_and_buildable() {
        let presets = builtin_presets();
        assert_eq!(presets.len(), BUILTIN_PRESET_IDS.len());
        for (p, id) in presets.iter().zip(BUILTIN_PRESET_IDS) {
            assert_eq!(p.id, *id);
            assert!(p.builtin && !p.requires_gpu);
            assert!(!p.name.is_empty() && !p.description.is_empty() && !p.emoji.is_empty());
            assert!(!p.chain.effects.is_empty());
            let chain = VoiceChain::build(&p.chain, 48_000, 480).unwrap_or_else(|e| panic!("{id}: {e}"));
            // ≤ ~25 ms total latency.
            assert!(chain.latency_samples() <= 1200, "{id}: {}", chain.latency_samples());
        }
        assert!(builtin_preset(DEFAULT_PRESET_ID).is_some());
        assert!(builtin_preset("p_nope").is_none());
    }
}
