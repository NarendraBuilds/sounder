/** The 18 built-in voice presets with example chains (ids match `BUILTIN_PRESET_IDS`). */
import type { ChainSpec, EffectSpec, Preset } from "../../bindings";

/** Ids of the built-in presets in display order (`sounder_dsp::presets::BUILTIN_PRESET_IDS`). */
export const BUILTIN_PRESET_IDS = [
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
] as const;

const chain = (effects: EffectSpec[], wet = 1, outputGainDb = 0): ChainSpec => ({ effects, wet, outputGainDb });
const hp = (hz: number): EffectSpec => ({ type: "filter", kind: "highPass", hz, q: 0.707, gainDb: 0 });
const lp = (hz: number): EffectSpec => ({ type: "filter", kind: "lowPass", hz, q: 0.707, gainDb: 0 });
const comp = (thresholdDb: number, ratio: number, makeupDb = 3): EffectSpec => ({
  type: "compressor",
  thresholdDb,
  ratio,
  attackMs: 5,
  releaseMs: 120,
  kneeDb: 6,
  makeupDb,
});

const DEFS: Record<(typeof BUILTIN_PRESET_IDS)[number], { name: string; emoji: string; description: string; chain: ChainSpec }> = {
  p_female_natural: {
    name: "Female (natural)",
    emoji: "👩",
    description: "Pitch up with formant shift for a believable feminine voice.",
    chain: chain([hp(90), { type: "pitchShift", semitones: 5, formantPercent: 14 }, {
      type: "eq",
      bands: [
        { kind: "peak", hz: 250, gainDb: -3, q: 1 },
        { kind: "highShelf", hz: 5000, gainDb: 2.5, q: 0.707 },
      ],
    }, comp(-22, 3)]),
  },
  p_female_bright: {
    name: "Female (bright)",
    emoji: "💁‍♀️",
    description: "Higher and airier, great for anime-style voices.",
    chain: chain([hp(110), { type: "pitchShift", semitones: 7, formantPercent: 20 }, {
      type: "eq",
      bands: [{ kind: "highShelf", hz: 6500, gainDb: 4, q: 0.707 }],
    }, comp(-20, 3)]),
  },
  p_male_deep: {
    name: "Male (deep)",
    emoji: "🧔",
    description: "Lower pitch and formants with extra chest.",
    chain: chain([{ type: "pitchShift", semitones: -4, formantPercent: -12 }, {
      type: "eq",
      bands: [{ kind: "lowShelf", hz: 140, gainDb: 3, q: 0.707 }],
    }, comp(-20, 3.5)]),
  },
  p_child: {
    name: "Child",
    emoji: "🧒",
    description: "Small vocal tract, high pitch.",
    chain: chain([hp(150), { type: "pitchShift", semitones: 8, formantPercent: 30 }, comp(-20, 2.5)]),
  },
  p_bass_earthquake: {
    name: "Bass Earthquake",
    emoji: "🌋",
    description: "Sub-harmonic rumble and saturation. Limited, never painful.",
    chain: chain([{ type: "pitchShift", semitones: -7, formantPercent: null }, { type: "subHarmonic", amount: 0.7, cutoffHz: 140 }, {
      type: "distortion",
      kind: "soft",
      driveDb: 10,
      toneHz: 2500,
      mix: 0.5,
    }, comp(-18, 6, 2)]),
  },
  p_robot: {
    name: "Robot",
    emoji: "🤖",
    description: "Ring modulation and a metallic comb.",
    chain: chain([{ type: "ringMod", freqHz: 55, mix: 0.7 }, { type: "flanger", rateHz: 0.1, depthMs: 0.5, delayMs: 3, feedback: 0.6, mix: 0.4 }, comp(-20, 4)]),
  },
  p_radio: {
    name: "Radio",
    emoji: "📻",
    description: "Band-limited broadcast voice with heavy compression.",
    chain: chain([hp(300), lp(4000), comp(-28, 6, 6), { type: "distortion", kind: "soft", driveDb: 4, toneHz: 3500, mix: 0.3 }]),
  },
  p_telephone: {
    name: "Telephone",
    emoji: "☎️",
    description: "Classic 300–3400 Hz phone line.",
    chain: chain([{ type: "filter", kind: "bandPass", hz: 1000, q: 0.7, gainDb: 0 }, hp(300), lp(3400), comp(-24, 5, 5)]),
  },
  p_megaphone: {
    name: "Megaphone",
    emoji: "📣",
    description: "Nasal mid boost and hard clipping.",
    chain: chain([hp(500), { type: "filter", kind: "peak", hz: 1800, q: 1.2, gainDb: 8 }, { type: "distortion", kind: "hard", driveDb: 14, toneHz: 4500, mix: 0.6 }, lp(5000)]),
  },
  p_demon: {
    name: "Demon",
    emoji: "😈",
    description: "Way down, growly, with a dark room.",
    chain: chain([{ type: "pitchShift", semitones: -9, formantPercent: -25 }, { type: "subHarmonic", amount: 0.4, cutoffHz: 180 }, {
      type: "distortion",
      kind: "fuzz",
      driveDb: 8,
      toneHz: 3000,
      mix: 0.35,
    }, { type: "reverb", roomSize: 0.5, damping: 0.7, predelayMs: 10, mix: 0.2 }]),
  },
  p_helium: {
    name: "Helium",
    emoji: "🎈",
    description: "Squeaky chipmunk voice (formants follow pitch).",
    chain: chain([{ type: "pitchShift", semitones: 12, formantPercent: null }, hp(200)]),
  },
  p_alien: {
    name: "Alien",
    emoji: "👽",
    description: "Pitch wobble, ring mod and a vocoder shimmer.",
    chain: chain([{ type: "pitchShift", semitones: 3, formantPercent: 35 }, { type: "ringMod", freqHz: 320, mix: 0.35 }, {
      type: "tremolo",
      rateHz: 7,
      depth: 0.3,
    }, { type: "vocoder", carrier: "square", carrierHz: 160, bands: 12, mix: 0.3 }]),
  },
  p_echo: {
    name: "Echo",
    emoji: "🔁",
    description: "Slap-back echo with feedback.",
    chain: chain([{ type: "delay", timeMs: 320, feedback: 0.4, lowpassHz: 5000, mix: 0.35 }]),
  },
  p_cave: {
    name: "Cave",
    emoji: "🕳️",
    description: "Large, dark, dripping space.",
    chain: chain([{ type: "reverb", roomSize: 0.85, damping: 0.6, predelayMs: 40, mix: 0.45 }, { type: "delay", timeMs: 180, feedback: 0.25, lowpassHz: 3000, mix: 0.15 }]),
  },
  p_stadium: {
    name: "Stadium",
    emoji: "🏟️",
    description: "Announcer in a huge arena.",
    chain: chain([comp(-22, 4, 4), { type: "reverb", roomSize: 0.95, damping: 0.3, predelayMs: 80, mix: 0.4 }, { type: "delay", timeMs: 450, feedback: 0.2, lowpassHz: 4000, mix: 0.2 }]),
  },
  p_autotune: {
    name: "Auto-tune",
    emoji: "🎤",
    description: "Hard-snapped T-Pain style pitch correction.",
    chain: chain([{ type: "autoTune", key: 0, scale: "chromatic", speed: 0.95, mix: 1 }, { type: "chorus", rateHz: 0.5, depthMs: 2, delayMs: 12, voices: 2, mix: 0.2 }, comp(-20, 3)]),
  },
  p_ghost: {
    name: "Ghost",
    emoji: "👻",
    description: "Whispery vocoder with an airy tail.",
    chain: chain([{ type: "vocoder", carrier: "noise", carrierHz: 120, bands: 20, mix: 0.7 }, { type: "pitchShift", semitones: 2, formantPercent: 10 }, {
      type: "reverb",
      roomSize: 0.8,
      damping: 0.2,
      predelayMs: 30,
      mix: 0.5,
    }], 0.9),
  },
  p_old_radio_crunch: {
    name: "Old Radio Crunch",
    emoji: "📼",
    description: "Bitcrushed AM radio from the 1940s.",
    chain: chain([hp(400), lp(3000), { type: "bitcrush", bits: 6, downsample: 4, mix: 0.6 }, { type: "distortion", kind: "soft", driveDb: 8, toneHz: 2500, mix: 0.4 }, comp(-24, 5, 4)]),
  },
};

/** Fresh copies of the built-in presets. */
export function builtinPresets(): Preset[] {
  return BUILTIN_PRESET_IDS.map((id) => {
    const d = DEFS[id];
    return {
      id,
      name: d.name,
      description: d.description,
      emoji: d.emoji,
      builtin: true,
      requiresGpu: false,
      chain: structuredClone(d.chain),
    };
  });
}

/** A sample user preset so the "My presets" section isn't empty. */
export function sampleUserPresets(): Preset[] {
  return [
    {
      id: "p_user_streamer",
      name: "Streamer Clean",
      description: "Tight gate, gentle EQ and compression.",
      emoji: "🎧",
      builtin: false,
      requiresGpu: false,
      chain: chain([
        { type: "gate", thresholdDb: -50, attackMs: 1, holdMs: 60, releaseMs: 120, rangeDb: 60 },
        hp(80),
        { type: "eq", bands: [{ kind: "peak", hz: 3000, gainDb: 2, q: 1 }] },
        comp(-20, 3),
      ]),
    },
  ];
}
