//! Procedurally generated starter pack (PRD §11.1: we ship no third-party audio).
//! Every sound is synthesized here at 48 kHz mono and licensed CC0 (`License::Generated`).
//!
//! Generation is deterministic: every random element comes from a [`Rng`] seeded per sound, so
//! the same build always produces bit-identical samples. Each sound is at most 4 s long, starts
//! and ends with a short fade (no clicks) and is peak-normalized to −1.5 dBFS sample peak and at
//! most −1.2 dBTP true peak.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};

use sounder_model::{DistortionKind, Facet, FilterKind};

use crate::Processor;
use crate::effects::biquad::{Biquad, BiquadCoefs};
use crate::effects::distortion::Distortion;
use crate::effects::reverb::Reverb;
use crate::util::{Rng, db_to_gain};

/// Sample rate of every starter sound.
pub const STARTER_SAMPLE_RATE: u32 = 48_000;
/// Longest starter sound, seconds.
pub const MAX_STARTER_SECONDS: f32 = 4.0;
/// Peak level every starter sound is normalized to, dBFS.
pub const STARTER_PEAK_DBFS: f32 = -1.5;
/// True-peak ceiling of every starter sound, dBTP (sounds with inter-sample overshoot are
/// attenuated further).
pub const STARTER_TRUE_PEAK_DBTP: f32 = -1.2;

const SR: f32 = STARTER_SAMPLE_RATE as f32;

/// One synthesized starter sound with its tile metadata.
pub struct StarterSound {
    /// Stable key, used to make installation idempotent (e.g. `airhorn`).
    pub key: &'static str,
    /// Display name (generic, no trademarks).
    pub name: String,
    /// Tile emoji.
    pub emoji: String,
    /// Tile color, `#rrggbb`.
    pub color: String,
    /// Taxonomy tags: `category` (`sfx` or `memes`), `memeType` (memes only) and `mood`.
    pub tags: BTreeMap<Facet, Vec<String>>,
    /// Mono, 48 kHz.
    pub samples: Vec<f32>,
}

/// Static description of one sound.
struct Spec {
    key: &'static str,
    name: &'static str,
    emoji: &'static str,
    color: &'static str,
    category: &'static str,
    meme_types: &'static [&'static str],
    moods: &'static [&'static str],
    synth: fn(&mut Rng) -> Vec<f32>,
}

const SPECS: &[Spec] = &[
    Spec { key: "airhorn", name: "Air Horn", emoji: "📯", color: "#ff5b5b", category: "memes", meme_types: &["hype-victory"], moods: &["hype"], synth: airhorn },
    Spec { key: "sad_trombone", name: "Sad Trombone", emoji: "🎺", color: "#6c8cff", category: "memes", meme_types: &["fail-sad"], moods: &["sad", "funny"], synth: sad_trombone },
    Spec { key: "rimshot", name: "Rimshot", emoji: "🥁", color: "#ffb347", category: "memes", meme_types: &["reaction"], moods: &["funny", "sarcastic"], synth: rimshot },
    Spec { key: "deep_boom", name: "Deep Boom", emoji: "💥", color: "#8b5cf6", category: "memes", meme_types: &["reaction"], moods: &["funny"], synth: deep_boom },
    Spec { key: "laser", name: "Laser Zap", emoji: "🔫", color: "#22d3ee", category: "sfx", meme_types: &[], moods: &["funny"], synth: laser },
    Spec { key: "coin", name: "Coin Pickup", emoji: "🪙", color: "#facc15", category: "memes", meme_types: &["gaming"], moods: &["wholesome"], synth: coin },
    Spec { key: "buzzer", name: "Wrong Buzzer", emoji: "❌", color: "#ef4444", category: "memes", meme_types: &["fail-sad"], moods: &["sarcastic"], synth: buzzer },
    Spec { key: "ding", name: "Correct Ding", emoji: "🔔", color: "#34d399", category: "sfx", meme_types: &[], moods: &["wholesome"], synth: ding },
    Spec { key: "alarm", name: "Alarm", emoji: "🚨", color: "#f97316", category: "sfx", meme_types: &[], moods: &["hype", "scary"], synth: alarm },
    Spec { key: "drumroll", name: "Drumroll", emoji: "🪘", color: "#f59e0b", category: "memes", meme_types: &["suspense"], moods: &["hype"], synth: drumroll },
    Spec { key: "whoosh", name: "Whoosh", emoji: "💨", color: "#94a3b8", category: "sfx", meme_types: &[], moods: &["hype"], synth: whoosh },
    Spec { key: "power_up", name: "Power Up", emoji: "⬆️", color: "#4ade80", category: "memes", meme_types: &["gaming"], moods: &["hype"], synth: power_up },
    Spec { key: "power_down", name: "Power Down", emoji: "⬇️", color: "#64748b", category: "memes", meme_types: &["fail-sad", "gaming"], moods: &["sad"], synth: power_down },
    Spec { key: "boing", name: "Boing", emoji: "🤸", color: "#f472b6", category: "memes", meme_types: &["confusion-absurd"], moods: &["funny"], synth: boing },
    Spec { key: "crickets", name: "Crickets", emoji: "🦗", color: "#65a30d", category: "memes", meme_types: &["confusion-absurd"], moods: &["sarcastic", "cringe"], synth: crickets },
    Spec { key: "tada", name: "Ta-da!", emoji: "🎉", color: "#e879f9", category: "memes", meme_types: &["hype-victory"], moods: &["wholesome", "hype"], synth: tada },
    Spec { key: "suspense_sting", name: "Suspense Sting", emoji: "😰", color: "#1e3a8a", category: "memes", meme_types: &["suspense"], moods: &["scary"], synth: suspense_sting },
    Spec { key: "glitch", name: "Glitch", emoji: "👾", color: "#a855f7", category: "sfx", meme_types: &[], moods: &["funny"], synth: glitch },
    Spec { key: "heartbeat", name: "Heartbeat", emoji: "💓", color: "#be123c", category: "sfx", meme_types: &[], moods: &["scary"], synth: heartbeat },
    Spec { key: "applause", name: "Applause", emoji: "👏", color: "#fbbf24", category: "memes", meme_types: &["wholesome", "hype-victory"], moods: &["wholesome", "sarcastic"], synth: applause },
    Spec { key: "record_scratch", name: "Record Scratch", emoji: "💿", color: "#0ea5e9", category: "memes", meme_types: &["reaction"], moods: &["funny"], synth: record_scratch },
    Spec { key: "countdown", name: "Countdown Beeps", emoji: "⏱️", color: "#14b8a6", category: "sfx", meme_types: &[], moods: &["hype"], synth: countdown },
];

/// Generate the starter pack (deterministic output).
pub fn starter_pack() -> Vec<StarterSound> {
    SPECS
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut rng = Rng::new(0x5_7A27_E200 + i as u64);
            let samples = finish((s.synth)(&mut rng));
            let mut tags = BTreeMap::new();
            tags.insert(Facet::Category, vec![s.category.to_string()]);
            if !s.meme_types.is_empty() {
                tags.insert(Facet::MemeType, s.meme_types.iter().map(|m| m.to_string()).collect());
            }
            tags.insert(Facet::Mood, s.moods.iter().map(|m| m.to_string()).collect());
            StarterSound {
                key: s.key,
                name: s.name.into(),
                emoji: s.emoji.into(),
                color: s.color.into(),
                tags,
                samples,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Synthesis toolkit
// ---------------------------------------------------------------------------------------------

fn samples(secs: f32) -> usize {
    (secs * SR) as usize
}

/// Time of sample `i`, seconds.
fn t(i: usize) -> f32 {
    i as f32 / SR
}

/// Trim to [`MAX_STARTER_SECONDS`], fade the edges, remove non-finite values and normalize.
fn finish(mut x: Vec<f32>) -> Vec<f32> {
    x.truncate(samples(MAX_STARTER_SECONDS));
    for v in x.iter_mut() {
        if !v.is_finite() {
            *v = 0.0;
        }
    }
    let len = x.len();
    let fin = samples(0.002).min(len);
    let fout = samples(0.015).min(len);
    for (i, v) in x.iter_mut().take(fin).enumerate() {
        *v *= i as f32 / fin as f32;
    }
    for (j, v) in x.iter_mut().rev().take(fout).enumerate() {
        *v *= j as f32 / fout as f32;
    }
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak > 1e-9 {
        let g = db_to_gain(STARTER_PEAK_DBFS) / peak;
        x.iter_mut().for_each(|v| *v *= g);
        // Inter-sample peaks (hard steps, square waves) can overshoot the sample peak: pull the
        // whole sound down until its true peak is under the ceiling too.
        let tp = crate::analysis::measure_loudness(&x, STARTER_SAMPLE_RATE).peak_dbtp;
        if tp > STARTER_TRUE_PEAK_DBTP {
            let g = db_to_gain(STARTER_TRUE_PEAK_DBTP - tp);
            x.iter_mut().for_each(|v| *v *= g);
        }
    }
    x
}

/// PolyBLEP residual for a unit step at phase 0.
fn blep(p: f32, dt: f32) -> f32 {
    if p < dt {
        let x = p / dt;
        x + x - x * x - 1.0
    } else if p > 1.0 - dt {
        let x = (p - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// Phase-accumulating oscillator with band-limited saw/square.
#[derive(Clone, Copy, Default)]
struct Osc {
    phase: f32,
}

impl Osc {
    fn at(phase: f32) -> Self {
        Self { phase }
    }

    fn advance(&mut self, hz: f32) -> (f32, f32) {
        let dt = (hz / SR).clamp(0.0, 0.45);
        let p = self.phase;
        self.phase += dt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        (p, dt)
    }

    fn sine(&mut self, hz: f32) -> f32 {
        let (p, _) = self.advance(hz);
        (TAU * p).sin()
    }

    fn saw(&mut self, hz: f32) -> f32 {
        let (p, dt) = self.advance(hz);
        2.0 * p - 1.0 - blep(p, dt)
    }

    fn square(&mut self, hz: f32) -> f32 {
        let (p, dt) = self.advance(hz);
        let naive = if p < 0.5 { 1.0 } else { -1.0 };
        naive + blep(p, dt) - blep((p + 0.5).fract(), dt)
    }
}

/// Linear attack, exponential decay (`tau` seconds), zero before `start`.
fn hit(time: f32, start: f32, attack: f32, tau: f32) -> f32 {
    let d = time - start;
    if d < 0.0 {
        0.0
    } else if d < attack {
        d / attack
    } else {
        (-(d - attack) / tau).exp()
    }
}

/// Gate with linear attack/release: 1 inside `[start, end)`.
fn gate(time: f32, start: f32, end: f32, ramp: f32) -> f32 {
    if time < start || time >= end + ramp {
        0.0
    } else if time < start + ramp {
        (time - start) / ramp
    } else if time < end {
        1.0
    } else {
        1.0 - (time - end) / ramp
    }
}

fn biquad(kind: FilterKind, hz: f32, q: f32, gain_db: f32) -> Biquad {
    Biquad::design(kind, STARTER_SAMPLE_RATE, hz, q, gain_db)
}

fn lowpass(hz: f32) -> Biquad {
    biquad(FilterKind::LowPass, hz, 0.707, 0.0)
}

fn highpass(hz: f32) -> Biquad {
    biquad(FilterKind::HighPass, hz, 0.707, 0.0)
}

fn bandpass(hz: f32, q: f32) -> Biquad {
    biquad(FilterKind::BandPass, hz, q, 0.0)
}

/// Run a processor over the whole buffer.
fn apply(mut fx: impl Processor, mut x: Vec<f32>) -> Vec<f32> {
    fx.process(&mut x);
    x
}

fn with_reverb(x: Vec<f32>, room: f32, damping: f32, mix: f32, tail_secs: f32) -> Vec<f32> {
    let mut x = x;
    x.extend(std::iter::repeat_n(0.0, samples(tail_secs)));
    apply(Reverb::new(STARTER_SAMPLE_RATE, room, damping, 0.0, mix), x)
}

/// A pitched drum hit: sine with an exponential pitch drop.
fn tom(out: &mut [f32], start: f32, f_hi: f32, f_lo: f32, tau: f32, amp: f32) {
    let mut osc = Osc::default();
    let s = samples(start);
    for (k, v) in out.iter_mut().skip(s).enumerate() {
        let d = t(k);
        let env = hit(d, 0.0, 0.002, tau);
        if env < 1e-4 && d > 0.01 {
            break;
        }
        let f = f_lo + (f_hi - f_lo) * (-d / 0.04).exp();
        *v += amp * env * osc.sine(f);
    }
}

/// A snare-ish noise burst (band-passed noise plus a short body tone).
fn snare(out: &mut [f32], rng: &mut Rng, start: f32, tau: f32, amp: f32) {
    let mut bp = bandpass(3500.0, 0.8);
    let mut osc = Osc::default();
    let s = samples(start);
    for (k, v) in out.iter_mut().skip(s).enumerate() {
        let d = t(k);
        let env = hit(d, 0.0, 0.001, tau);
        if env < 1e-4 && d > 0.01 {
            break;
        }
        let body = osc.sine(190.0) * hit(d, 0.0, 0.001, 0.03);
        *v += amp * (env * bp.tick(rng.bipolar()) * 1.6 + 0.5 * body);
    }
}

// ---------------------------------------------------------------------------------------------
// Sounds
// ---------------------------------------------------------------------------------------------

fn airhorn(_: &mut Rng) -> Vec<f32> {
    let n = samples(2.0);
    let blasts = [(0.0f32, 0.22f32), (0.28, 0.5), (0.58, 1.75)];
    let mut oscs = [Osc::at(0.0), Osc::at(0.31), Osc::at(0.62), Osc::at(0.17)];
    let mut hp = highpass(250.0);
    let mut peak = biquad(FilterKind::Peak, 2400.0, 1.0, 6.0);
    let mut lp = lowpass(6000.0);
    (0..n)
        .map(|i| {
            let time = t(i);
            let env: f32 = blasts.iter().map(|&(s, e)| gate(time, s, e, 0.012)).sum();
            // Each blast starts slightly sharp and settles.
            let start = blasts.iter().rev().find(|(s, _)| time >= *s).map_or(0.0, |(s, _)| *s);
            let bend = 1.0 + 0.03 * (-(time - start) / 0.05).exp();
            let f = 466.0 * bend;
            let tone = oscs[0].saw(f) + oscs[1].saw(f * 1.006) + 0.6 * oscs[2].saw(f * 1.5) + 0.4 * oscs[3].saw(f * 2.0);
            let v = (2.2 * tone).tanh() * env;
            lp.tick(peak.tick(hp.tick(v)))
        })
        .collect()
}

fn sad_trombone(_: &mut Rng) -> Vec<f32> {
    let notes = [(0.0f32, 0.42f32, 233.1f32), (0.45, 0.87, 220.0), (0.9, 1.32, 207.7), (1.35, 2.9, 196.0)];
    let n = samples(3.1);
    let mut osc = Osc::default();
    let mut lp = lowpass(1400.0);
    let mut vib = Osc::default();
    (0..n)
        .map(|i| {
            let time = t(i);
            let Some(&(s, e, f)) = notes.iter().find(|(s, e, _)| time >= *s && time < e + 0.06) else {
                return lp.tick(0.0);
            };
            let env = gate(time, s, e, 0.05);
            let last = s >= 1.35;
            let depth = if last { 0.035 * ((time - s) / 0.6).min(1.0) } else { 0.004 };
            let f = f * (1.0 + depth * vib.sine(if last { 5.0 } else { 6.0 }));
            // "Wah": brightness follows the envelope.
            let v = osc.saw(f) * env * (0.6 + 0.4 * env);
            lp.tick(v)
        })
        .collect()
}

fn rimshot(rng: &mut Rng) -> Vec<f32> {
    let mut out = vec![0.0f32; samples(1.6)];
    tom(&mut out, 0.0, 260.0, 150.0, 0.12, 0.8);
    tom(&mut out, 0.17, 200.0, 110.0, 0.14, 0.9);
    snare(&mut out, rng, 0.42, 0.08, 0.7);
    // Crash cymbal: high-passed noise with a long decay.
    let mut hp = highpass(6000.0);
    let mut hp2 = highpass(4000.0);
    for (k, v) in out.iter_mut().enumerate().skip(samples(0.42)) {
        let env = hit(t(k), 0.42, 0.002, 0.45);
        *v += 0.6 * env * hp2.tick(hp.tick(rng.bipolar()));
    }
    out
}

fn deep_boom(rng: &mut Rng) -> Vec<f32> {
    let n = samples(2.2);
    let mut osc = Osc::default();
    let mut sub = Osc::default();
    let mut click_lp = lowpass(1200.0);
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let time = t(i);
            let env = hit(time, 0.0, 0.004, 0.55);
            let f = 38.0 + 90.0 * (-time / 0.08).exp();
            let body = osc.sine(f) + 0.5 * sub.sine(f * 0.5);
            let click = click_lp.tick(rng.bipolar()) * hit(time, 0.0, 0.0005, 0.012);
            (1.8 * body * env).tanh() + 0.8 * click
        })
        .collect();
    with_reverb(x, 0.6, 0.7, 0.18, 0.4)
}

fn laser(_: &mut Rng) -> Vec<f32> {
    let n = samples(0.55);
    let mut osc = Osc::default();
    let mut lfo = Osc::default();
    let mut lp = lowpass(9000.0);
    (0..n)
        .map(|i| {
            let time = t(i);
            let f = 180.0 + 2600.0 * (-time / 0.09).exp();
            let f = f * (1.0 + 0.08 * lfo.sine(38.0));
            lp.tick(osc.square(f) * hit(time, 0.0, 0.002, 0.16))
        })
        .collect()
}

fn coin(_: &mut Rng) -> Vec<f32> {
    let n = samples(0.6);
    let mut osc = Osc::default();
    let mut lp = lowpass(8000.0);
    (0..n)
        .map(|i| {
            let time = t(i);
            let (f, env) = if time < 0.075 { (987.8, 1.0) } else { (1318.5, hit(time, 0.075, 0.001, 0.16)) };
            lp.tick(0.7 * osc.square(f) * env)
        })
        .collect()
}

fn buzzer(_: &mut Rng) -> Vec<f32> {
    let n = samples(1.0);
    let (mut a, mut b) = (Osc::default(), Osc::at(0.4));
    let mut lp = lowpass(2500.0);
    (0..n)
        .map(|i| {
            let time = t(i);
            let v = a.saw(92.0) + b.square(97.0) * 0.7;
            lp.tick((2.5 * v).tanh() * gate(time, 0.0, 0.85, 0.01))
        })
        .collect()
}

fn ding(_: &mut Rng) -> Vec<f32> {
    let n = samples(2.2);
    let partials = [(1.0f32, 1.0f32, 1.4f32), (2.76, 0.5, 0.7), (5.40, 0.3, 0.35), (8.93, 0.15, 0.18), (2.0, 0.35, 1.0)];
    let mut oscs = [Osc::default(); 5];
    (0..n)
        .map(|i| {
            let time = t(i);
            partials
                .iter()
                .zip(oscs.iter_mut())
                .map(|(&(ratio, amp, tau), o)| amp * o.sine(1318.5 * ratio) * hit(time, 0.0, 0.001, tau))
                .sum()
        })
        .collect()
}

fn alarm(_: &mut Rng) -> Vec<f32> {
    let n = samples(3.0);
    let mut osc = Osc::default();
    let mut lp = lowpass(5000.0);
    (0..n)
        .map(|i| {
            let time = t(i);
            // Hi-lo siren, 4 cycles per second.
            let hi = (time * 4.0).fract() < 0.5;
            let f = if hi { 960.0 } else { 770.0 };
            lp.tick(0.8 * osc.square(f) * gate(time, 0.0, 2.9, 0.02))
        })
        .collect()
}

fn drumroll(rng: &mut Rng) -> Vec<f32> {
    let mut out = vec![0.0f32; samples(3.6)];
    let roll_end = 2.3f32;
    let mut time = 0.0f32;
    while time < roll_end {
        let amp = 0.25 + 0.55 * (time / roll_end);
        let jitter = rng.range(-0.003, 0.003);
        snare(&mut out, rng, (time + jitter).max(0.0), 0.035, amp);
        time += 0.042;
    }
    snare(&mut out, rng, roll_end + 0.05, 0.12, 1.0);
    tom(&mut out, roll_end + 0.05, 120.0, 55.0, 0.35, 1.2);
    let mut hp = highpass(5000.0);
    for (k, v) in out.iter_mut().enumerate().skip(samples(roll_end + 0.05)) {
        *v += 0.7 * hit(t(k), roll_end + 0.05, 0.002, 0.6) * hp.tick(rng.bipolar());
    }
    out
}

fn whoosh(rng: &mut Rng) -> Vec<f32> {
    let n = samples(1.2);
    let mut bp = bandpass(400.0, 1.2);
    let mut bp2 = bandpass(400.0, 1.2);
    (0..n)
        .map(|i| {
            let time = t(i);
            let x = time / 1.2;
            // Centre sweeps up then down; amplitude swells in the middle.
            let centre = 300.0 * (2.0f32).powf(3.6 * (PI * x).sin());
            if i % 32 == 0 {
                bp.set_coefs(BiquadCoefs::design(FilterKind::BandPass, STARTER_SAMPLE_RATE, centre, 1.2, 0.0));
                bp2.set_coefs(BiquadCoefs::design(FilterKind::BandPass, STARTER_SAMPLE_RATE, centre * 1.5, 1.5, 0.0));
            }
            let env = (PI * x).sin().powf(2.0);
            let nz = rng.bipolar();
            env * (bp.tick(nz) + 0.5 * bp2.tick(nz))
        })
        .collect()
}

fn power_up(_: &mut Rng) -> Vec<f32> {
    let n = samples(1.0);
    let mut osc = Osc::default();
    let mut lp = lowpass(9000.0);
    (0..n)
        .map(|i| {
            let time = t(i);
            let step = (time / 0.065).floor().min(13.0);
            // Rising arpeggio (major triads) with a slight upward glide inside each step.
            let semis = [0.0f32, 4.0, 7.0][step as usize % 3] + 12.0 * (step / 3.0).floor();
            let glide = 1.0 + 0.03 * ((time / 0.065).fract());
            let f = 262.0 * 2f32.powf(semis / 12.0) * glide;
            lp.tick(0.6 * osc.square(f) * gate(time, 0.0, 0.92, 0.01))
        })
        .collect()
}

fn power_down(_: &mut Rng) -> Vec<f32> {
    let n = samples(1.3);
    let mut osc = Osc::default();
    let mut lp = lowpass(4000.0);
    (0..n)
        .map(|i| {
            let time = t(i);
            let step = (time / 0.05).floor();
            let f = 1200.0 * (0.89f32).powf(step);
            lp.tick(0.7 * osc.square(f.max(40.0)) * (1.0 - time / 1.3).max(0.0))
        })
        .collect()
}

fn boing(_: &mut Rng) -> Vec<f32> {
    let n = samples(1.0);
    let mut osc = Osc::default();
    let mut wob = Osc::default();
    (0..n)
        .map(|i| {
            let time = t(i);
            let f = 190.0 + 120.0 * (-time * 3.5).exp() * wob.sine(14.0) + 60.0 * (-time * 6.0).exp();
            let v = osc.sine(f) + 0.3 * (TAU * 2.0 * osc.phase).sin();
            v * hit(time, 0.0, 0.003, 0.35)
        })
        .collect()
}

fn crickets(rng: &mut Rng) -> Vec<f32> {
    let n = samples(3.6);
    let mut out = vec![0.0f32; n];
    for (cricket, (f, offset, period)) in [(4600.0f32, 0.05f32, 0.62f32), (4150.0, 0.33, 0.71)].into_iter().enumerate() {
        let mut osc = Osc::at(cricket as f32 * 0.3);
        for (i, v) in out.iter_mut().enumerate() {
            let time = t(i);
            let local = time - offset;
            if local < 0.0 {
                continue;
            }
            let in_chirp = local % period;
            // Each chirp: 3 pulses of 18 ms, 30 ms apart.
            let pulse = (in_chirp / 0.03).floor();
            let in_pulse = in_chirp % 0.03;
            let on = pulse < 3.0 && in_pulse < 0.018;
            let env = if on { (PI * in_pulse / 0.018).sin() } else { 0.0 };
            *v += 0.5 * env * osc.sine(f);
        }
    }
    // Faint night air.
    let mut lp = lowpass(800.0);
    for v in out.iter_mut() {
        *v += 0.02 * lp.tick(rng.bipolar());
    }
    out
}

fn tada(_: &mut Rng) -> Vec<f32> {
    let n = samples(2.0);
    let chord = [523.3f32, 659.3, 784.0, 1046.5];
    let mut oscs = [Osc::default(), Osc::at(0.2), Osc::at(0.5), Osc::at(0.7)];
    let mut lp = lowpass(3500.0);
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let time = t(i);
            let env = gate(time, 0.0, 0.11, 0.008) * 0.8 + hit(time, 0.16, 0.01, 0.6);
            let tone: f32 = chord.iter().zip(oscs.iter_mut()).map(|(&f, o)| o.saw(f)).sum();
            lp.tick(tone * env * 0.4)
        })
        .collect();
    with_reverb(x, 0.55, 0.5, 0.2, 0.6)
}

fn suspense_sting(_: &mut Rng) -> Vec<f32> {
    let n = samples(3.4);
    let freqs = [49.0f32, 49.3, 98.0, 73.4, 146.8];
    let mut oscs = [Osc::default(), Osc::at(0.25), Osc::at(0.5), Osc::at(0.1), Osc::at(0.8)];
    let mut lp = lowpass(900.0);
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let time = t(i);
            let env = hit(time, 0.0, 0.05, 1.3);
            let tone: f32 = freqs.iter().zip(oscs.iter_mut()).map(|(&f, o)| o.saw(f)).sum();
            lp.tick(tone * env * 0.3)
        })
        .collect();
    let x = apply(Distortion::new(STARTER_SAMPLE_RATE, DistortionKind::Soft, 12.0, 2500.0, 0.7), x);
    with_reverb(x, 0.8, 0.5, 0.25, 0.5)
}

fn glitch(rng: &mut Rng) -> Vec<f32> {
    let n = samples(0.8);
    let mut out = Vec::with_capacity(n);
    let mut osc = Osc::default();
    while out.len() < n {
        let seg = samples(rng.range(0.015, 0.07));
        let kind = (rng.next_f32() * 3.0) as u32;
        let f = rng.range(150.0, 3000.0);
        let hold = 1 + (rng.next_f32() * 12.0) as usize;
        let mut held = 0.0f32;
        for k in 0..seg {
            let v = match kind {
                0 => osc.square(f),
                1 => rng.bipolar() * 0.7,
                _ => osc.saw(f * 0.5),
            };
            if k % hold == 0 {
                held = (v * 6.0).round() / 6.0;
            }
            out.push(held * 0.8);
        }
    }
    apply_lowpass(out, 12_000.0)
}

fn heartbeat(_: &mut Rng) -> Vec<f32> {
    let mut out = vec![0.0f32; samples(2.4)];
    for beat in [0.0f32, 1.05] {
        tom(&mut out, beat, 90.0, 48.0, 0.09, 1.0);
        tom(&mut out, beat + 0.24, 80.0, 45.0, 0.08, 0.75);
    }
    apply_lowpass(out, 300.0)
}

fn apply_lowpass(mut x: Vec<f32>, hz: f32) -> Vec<f32> {
    let mut lp = lowpass(hz);
    x.iter_mut().for_each(|v| *v = lp.tick(*v));
    x
}

fn applause(rng: &mut Rng) -> Vec<f32> {
    let n = samples(3.6);
    let mut out = vec![0.0f32; n];
    let mut bp = bandpass(1800.0, 0.9);
    let mut time = 0.0f32;
    while time < 3.3 {
        // Density and loudness swell in and fade out.
        let swell = (time / 0.4).min(1.0) * (1.0 - ((time - 2.4) / 0.9).clamp(0.0, 1.0));
        let start = samples(time);
        let amp = rng.range(0.3, 1.0) * swell.max(0.05);
        let len = samples(rng.range(0.004, 0.012));
        for k in 0..len.min(n.saturating_sub(start)) {
            let env = 1.0 - k as f32 / len as f32;
            out[start + k] += amp * env * rng.bipolar();
        }
        time += rng.range(0.004, 0.03) / swell.max(0.3);
    }
    out.iter_mut().for_each(|v| *v = bp.tick(*v));
    with_reverb(out, 0.5, 0.6, 0.15, 0.3)
}

fn record_scratch(rng: &mut Rng) -> Vec<f32> {
    let n = samples(0.8);
    let mut bp = bandpass(800.0, 2.0);
    let mut osc = Osc::default();
    (0..n)
        .map(|i| {
            let time = t(i);
            // Two strokes (forward, back): speed profile 0 → 1 → 0 per stroke.
            let stroke = (time / 0.35).min(1.999);
            let local = stroke.fract();
            let speed = (PI * local).sin();
            if i % 32 == 0 {
                bp.set_coefs(BiquadCoefs::design(FilterKind::BandPass, STARTER_SAMPLE_RATE, 400.0 + 2600.0 * speed, 2.0, 0.0));
            }
            let tone = osc.saw(120.0 + 520.0 * speed);
            let env = gate(time, 0.0, 0.7, 0.02) * (0.3 + 0.7 * speed);
            env * (0.8 * bp.tick(rng.bipolar()) + 0.35 * tone)
        })
        .collect()
}

fn countdown(_: &mut Rng) -> Vec<f32> {
    let n = samples(3.8);
    let mut osc = Osc::default();
    (0..n)
        .map(|i| {
            let time = t(i);
            let (f, env) = if time < 3.0 {
                let beat = time.floor();
                (880.0, gate(time, beat, beat + 0.14, 0.005))
            } else {
                (1760.0, gate(time, 3.0, 3.6, 0.005))
            };
            0.6 * osc.sine(f) * env + 0.2 * (TAU * 2.0 * osc.phase).sin() * env
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{measure_loudness, peak_db};

    #[test]
    fn about_twenty_sounds_with_unique_keys_and_tags() {
        let pack = starter_pack();
        assert!(pack.len() >= 18 && pack.len() <= 24, "{}", pack.len());
        let mut keys: Vec<_> = pack.iter().map(|s| s.key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), pack.len());
        let defs = sounder_model::taxonomy::taxonomy();
        let known = |facet: Facet, id: &str| {
            defs.iter().find(|d| d.facet == facet).is_some_and(|d| d.values.iter().any(|v| v.id == id))
        };
        for s in &pack {
            let cat = &s.tags[&Facet::Category];
            assert!(cat == &vec!["sfx".to_string()] || cat == &vec!["memes".to_string()], "{}", s.key);
            assert!(!s.tags[&Facet::Mood].is_empty());
            for (facet, values) in &s.tags {
                for v in values {
                    assert!(known(*facet, v), "{}: unknown {facet:?} value {v}", s.key);
                }
            }
            assert_eq!(cat[0] == "memes", s.tags.contains_key(&Facet::MemeType), "{}", s.key);
            assert!(s.color.len() == 7 && s.color.starts_with('#'));
            assert!(!s.name.is_empty() && !s.emoji.is_empty());
        }
    }

    #[test]
    fn levels_lengths_and_edges() {
        for s in starter_pack() {
            let secs = s.samples.len() as f32 / SR;
            assert!(secs > 0.2 && secs <= MAX_STARTER_SECONDS, "{}: {secs}", s.key);
            assert!(s.samples.iter().all(|v| v.is_finite()));
            let peak = peak_db(&s.samples);
            assert!(peak <= STARTER_PEAK_DBFS + 1e-3 && peak > -6.0, "{}: {peak}", s.key);
            let tp = measure_loudness(&s.samples, STARTER_SAMPLE_RATE).peak_dbtp;
            assert!(tp <= -1.0, "{}: true peak {tp}", s.key);
            let rms = crate::analysis::rms_db(&s.samples);
            assert!(rms > -40.0, "{}: nearly silent ({rms} dBFS RMS)", s.key);
            eprintln!("{:16} {secs:.2} s  peak {peak:6.2} dBFS  true peak {tp:6.2} dBTP  rms {rms:6.1}", s.key);
            assert_eq!(s.samples[0], 0.0, "{}", s.key);
            assert!(s.samples[s.samples.len() - 1].abs() < 1e-3, "{}", s.key);
        }
    }

    #[test]
    fn deterministic() {
        let a = starter_pack();
        let b = starter_pack();
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.key, y.key);
            assert!(x.samples == y.samples, "{} differs", x.key);
        }
    }
}
