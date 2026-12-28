/**
 * UI metadata for every `EffectSpec` variant: labels, defaults and parameter ranges/units for the
 * preset editor, plus small pure helpers to edit chains immutably.
 */
import type { CarrierKind, ChainSpec, DistortionKind, EffectSpec, EqBand, FilterKind, Scale } from "../bindings";
import { formatHz } from "./format";

/** Discriminant of an effect. */
export type EffectType = EffectSpec["type"];

/** A numeric slider parameter. */
export interface NumberParam {
  kind: "number";
  key: string;
  label: string;
  min: number;
  max: number;
  step: number;
  unit: string;
  /** Logarithmic slider (frequencies, times). */
  log?: boolean;
  integer?: boolean;
}

/** A numeric parameter that may be `null` (e.g. formant preservation off). */
export interface OptionalNumberParam extends Omit<NumberParam, "kind"> {
  kind: "optionalNumber";
  /** Checkbox label; checked = the value is set. */
  toggleLabel: string;
  /** Value used when the checkbox is turned on. */
  defaultValue: number;
}

/** A choice parameter. */
export interface SelectParam {
  kind: "select";
  key: string;
  label: string;
  options: { value: string | number; label: string }[];
}

/** The 8-band EQ editor. */
export interface BandsParam {
  kind: "bands";
  key: "bands";
  label: string;
  maxBands: number;
}

/** Any editable effect parameter. */
export type ParamDef = NumberParam | OptionalNumberParam | SelectParam | BandsParam;

/** Display metadata of one effect type. */
export interface EffectMeta {
  type: EffectType;
  label: string;
  emoji: string;
  description: string;
  params: ParamDef[];
  /** A fresh block with sensible defaults. */
  create: () => EffectSpec;
}

const num = (key: string, label: string, min: number, max: number, step: number, unit: string, extra: Partial<NumberParam> = {}): NumberParam => ({
  kind: "number",
  key,
  label,
  min,
  max,
  step,
  unit,
  ...extra,
});

const mix = (): NumberParam => num("mix", "Mix", 0, 1, 0.01, "%");

/** Filter kind options. */
export const FILTER_KINDS: { value: FilterKind; label: string }[] = [
  { value: "highPass", label: "High-pass" },
  { value: "lowPass", label: "Low-pass" },
  { value: "bandPass", label: "Band-pass" },
  { value: "notch", label: "Notch" },
  { value: "peak", label: "Peak" },
  { value: "lowShelf", label: "Low shelf" },
  { value: "highShelf", label: "High shelf" },
];

/** Distortion kind options. */
export const DISTORTION_KINDS: { value: DistortionKind; label: string }[] = [
  { value: "soft", label: "Soft clip" },
  { value: "hard", label: "Hard clip" },
  { value: "fuzz", label: "Fuzz" },
];

/** Ring/vocoder carrier options. */
export const CARRIER_KINDS: { value: CarrierKind; label: string }[] = [
  { value: "saw", label: "Saw" },
  { value: "square", label: "Square" },
  { value: "noise", label: "Noise (whisper)" },
];

/** Auto-tune scale options. */
export const SCALES: { value: Scale; label: string }[] = [
  { value: "chromatic", label: "Chromatic" },
  { value: "major", label: "Major" },
  { value: "minor", label: "Minor" },
  { value: "pentatonicMajor", label: "Pentatonic major" },
  { value: "pentatonicMinor", label: "Pentatonic minor" },
];

/** Pitch-class names, C = 0. */
export const NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/** Maximum bands of the parametric EQ (PRD FR-2.1). */
export const MAX_EQ_BANDS = 8;

/** Per-effect metadata: label, description, default spec and editable parameters. */
export const EFFECTS: Record<EffectType, EffectMeta> = {
  pitchShift: {
    type: "pitchShift",
    label: "Pitch shift",
    emoji: "🎚️",
    description: "Shift pitch, keep duration. Preserve formants for natural gender/age changes.",
    params: [
      num("semitones", "Pitch", -24, 24, 0.5, " st"),
      {
        kind: "optionalNumber",
        key: "formantPercent",
        label: "Formant shift",
        toggleLabel: "Preserve formants",
        min: -50,
        max: 50,
        step: 1,
        unit: "%",
        defaultValue: 0,
      },
    ],
    create: () => ({ type: "pitchShift", semitones: 4, formantPercent: 0 }),
  },
  formantShift: {
    type: "formantShift",
    label: "Formant shift",
    emoji: "🗣️",
    description: "Move vocal-tract resonances without changing pitch.",
    params: [num("percent", "Formant", -50, 50, 1, "%")],
    create: () => ({ type: "formantShift", percent: 10 }),
  },
  filter: {
    type: "filter",
    label: "Filter",
    emoji: "🔉",
    description: "Single biquad filter (high/low/band-pass, notch, peak, shelves).",
    params: [
      { kind: "select", key: "kind", label: "Type", options: FILTER_KINDS },
      num("hz", "Frequency", 20, 20000, 1, " Hz", { log: true }),
      num("q", "Q", 0.1, 18, 0.1, ""),
      num("gainDb", "Gain", -24, 24, 0.5, " dB"),
    ],
    create: () => ({ type: "filter", kind: "highPass", hz: 120, q: 0.707, gainDb: 0 }),
  },
  eq: {
    type: "eq",
    label: "Parametric EQ",
    emoji: "📊",
    description: "Up to 8 bands.",
    params: [{ kind: "bands", key: "bands", label: "Bands", maxBands: MAX_EQ_BANDS }],
    create: () => ({
      type: "eq",
      bands: [
        { kind: "lowShelf", hz: 120, gainDb: 0, q: 0.707 },
        { kind: "peak", hz: 1000, gainDb: 0, q: 1 },
        { kind: "highShelf", hz: 6000, gainDb: 0, q: 0.707 },
      ],
    }),
  },
  compressor: {
    type: "compressor",
    label: "Compressor",
    emoji: "🗜️",
    description: "Evens out loud and quiet parts.",
    params: [
      num("thresholdDb", "Threshold", -60, 0, 0.5, " dB"),
      num("ratio", "Ratio", 1, 20, 0.1, ":1"),
      num("attackMs", "Attack", 0.1, 100, 0.1, " ms", { log: true }),
      num("releaseMs", "Release", 10, 1000, 1, " ms", { log: true }),
      num("kneeDb", "Knee", 0, 24, 0.5, " dB"),
      num("makeupDb", "Makeup", 0, 24, 0.5, " dB"),
    ],
    create: () => ({ type: "compressor", thresholdDb: -20, ratio: 4, attackMs: 5, releaseMs: 120, kneeDb: 6, makeupDb: 4 }),
  },
  gate: {
    type: "gate",
    label: "Noise gate",
    emoji: "🚪",
    description: "Silences the signal below a threshold.",
    params: [
      num("thresholdDb", "Threshold", -90, 0, 0.5, " dB"),
      num("attackMs", "Attack", 0.1, 50, 0.1, " ms", { log: true }),
      num("holdMs", "Hold", 0, 500, 1, " ms"),
      num("releaseMs", "Release", 5, 1000, 1, " ms", { log: true }),
      num("rangeDb", "Range", 0, 90, 1, " dB"),
    ],
    create: () => ({ type: "gate", thresholdDb: -50, attackMs: 1, holdMs: 50, releaseMs: 120, rangeDb: 60 }),
  },
  distortion: {
    type: "distortion",
    label: "Distortion",
    emoji: "🔥",
    description: "Saturation, clipping or fuzz.",
    params: [
      { kind: "select", key: "kind", label: "Type", options: DISTORTION_KINDS },
      num("driveDb", "Drive", 0, 48, 0.5, " dB"),
      num("toneHz", "Tone", 500, 12000, 10, " Hz", { log: true }),
      mix(),
    ],
    create: () => ({ type: "distortion", kind: "soft", driveDb: 12, toneHz: 4000, mix: 0.6 }),
  },
  bitcrush: {
    type: "bitcrush",
    label: "Bitcrush",
    emoji: "👾",
    description: "Lo-fi: reduce bit depth and sample rate.",
    params: [num("bits", "Bits", 2, 16, 0.5, " bit"), num("downsample", "Downsample", 1, 32, 1, "×", { integer: true }), mix()],
    create: () => ({ type: "bitcrush", bits: 8, downsample: 4, mix: 0.7 }),
  },
  chorus: {
    type: "chorus",
    label: "Chorus",
    emoji: "👥",
    description: "Thickens the voice with detuned copies.",
    params: [
      num("rateHz", "Rate", 0.05, 5, 0.01, " Hz", { log: true }),
      num("depthMs", "Depth", 0, 10, 0.1, " ms"),
      num("delayMs", "Delay", 1, 40, 0.5, " ms"),
      num("voices", "Voices", 1, 6, 1, "", { integer: true }),
      mix(),
    ],
    create: () => ({ type: "chorus", rateHz: 0.8, depthMs: 3, delayMs: 15, voices: 3, mix: 0.5 }),
  },
  flanger: {
    type: "flanger",
    label: "Flanger",
    emoji: "🌀",
    description: "Jet-plane sweep.",
    params: [
      num("rateHz", "Rate", 0.05, 5, 0.01, " Hz", { log: true }),
      num("depthMs", "Depth", 0, 5, 0.05, " ms"),
      num("delayMs", "Delay", 0.1, 10, 0.1, " ms"),
      num("feedback", "Feedback", -0.95, 0.95, 0.01, ""),
      mix(),
    ],
    create: () => ({ type: "flanger", rateHz: 0.3, depthMs: 2, delayMs: 2, feedback: 0.5, mix: 0.5 }),
  },
  delay: {
    type: "delay",
    label: "Delay / Echo",
    emoji: "🔁",
    description: "Echo with feedback and a darkening low-pass.",
    params: [
      num("timeMs", "Time", 10, 1500, 1, " ms", { log: true }),
      num("feedback", "Feedback", 0, 0.95, 0.01, ""),
      num("lowpassHz", "Low-pass", 500, 20000, 10, " Hz", { log: true }),
      mix(),
    ],
    create: () => ({ type: "delay", timeMs: 280, feedback: 0.35, lowpassHz: 6000, mix: 0.3 }),
  },
  reverb: {
    type: "reverb",
    label: "Reverb",
    emoji: "🏛️",
    description: "Algorithmic room/hall reverb.",
    params: [
      num("roomSize", "Room size", 0, 1, 0.01, ""),
      num("damping", "Damping", 0, 1, 0.01, ""),
      num("predelayMs", "Pre-delay", 0, 200, 1, " ms"),
      mix(),
    ],
    create: () => ({ type: "reverb", roomSize: 0.6, damping: 0.4, predelayMs: 20, mix: 0.3 }),
  },
  ringMod: {
    type: "ringMod",
    label: "Ring modulator",
    emoji: "🤖",
    description: "Metallic, robotic tone.",
    params: [num("freqHz", "Frequency", 1, 2000, 1, " Hz", { log: true }), mix()],
    create: () => ({ type: "ringMod", freqHz: 60, mix: 0.6 }),
  },
  vocoder: {
    type: "vocoder",
    label: "Vocoder",
    emoji: "📟",
    description: "Your voice shapes a synthetic carrier.",
    params: [
      { kind: "select", key: "carrier", label: "Carrier", options: CARRIER_KINDS },
      num("carrierHz", "Carrier pitch", 40, 800, 1, " Hz", { log: true }),
      num("bands", "Bands", 4, 32, 1, "", { integer: true }),
      mix(),
    ],
    create: () => ({ type: "vocoder", carrier: "saw", carrierHz: 110, bands: 16, mix: 0.8 }),
  },
  autoTune: {
    type: "autoTune",
    label: "Auto-tune",
    emoji: "🎤",
    description: "Snaps pitch to a musical scale.",
    params: [
      { kind: "select", key: "key", label: "Key", options: NOTE_NAMES.map((n, i) => ({ value: i, label: n })) },
      { kind: "select", key: "scale", label: "Scale", options: SCALES },
      num("speed", "Snap speed", 0, 1, 0.01, ""),
      mix(),
    ],
    create: () => ({ type: "autoTune", key: 0, scale: "chromatic", speed: 0.8, mix: 1 }),
  },
  subHarmonic: {
    type: "subHarmonic",
    label: "Sub-harmonic",
    emoji: "🌋",
    description: "Adds an octave-down rumble.",
    params: [num("amount", "Amount", 0, 1, 0.01, ""), num("cutoffHz", "Cutoff", 40, 400, 1, " Hz", { log: true })],
    create: () => ({ type: "subHarmonic", amount: 0.5, cutoffHz: 150 }),
  },
  tremolo: {
    type: "tremolo",
    label: "Tremolo",
    emoji: "〰️",
    description: "Pulsing volume.",
    params: [num("rateHz", "Rate", 0.1, 20, 0.1, " Hz", { log: true }), num("depth", "Depth", 0, 1, 0.01, "")],
    create: () => ({ type: "tremolo", rateHz: 6, depth: 0.5 }),
  },
  gain: {
    type: "gain",
    label: "Gain",
    emoji: "🔊",
    description: "Level trim.",
    params: [num("db", "Gain", -24, 24, 0.5, " dB")],
    create: () => ({ type: "gain", db: 0 }),
  },
};

/** Effect types in the order the "Add effect" menu lists them. */
export const EFFECT_TYPES: EffectType[] = [
  "pitchShift",
  "formantShift",
  "filter",
  "eq",
  "compressor",
  "gate",
  "distortion",
  "bitcrush",
  "chorus",
  "flanger",
  "delay",
  "reverb",
  "ringMod",
  "vocoder",
  "autoTune",
  "subHarmonic",
  "tremolo",
  "gain",
];

/** A new block of `type` with default parameters. */
export function defaultEffect(type: EffectType): EffectSpec {
  return EFFECTS[type].create();
}

/** Read a parameter value from a block (loosely typed). */
export function effectParam(effect: EffectSpec, key: string): unknown {
  return (effect as unknown as Record<string, unknown>)[key];
}

/** Return a copy of `effect` with one parameter replaced. Unknown keys are ignored. */
export function setEffectParam(effect: EffectSpec, key: string, value: unknown): EffectSpec {
  if (key === "type" || !(key in effect)) return effect;
  return { ...effect, [key]: value } as EffectSpec;
}

/** Replace one EQ band. */
export function setEqBand(effect: EffectSpec, index: number, band: EqBand): EffectSpec {
  if (effect.type !== "eq") return effect;
  return { ...effect, bands: effect.bands.map((b, i) => (i === index ? band : b)) };
}

/** Immutable chain edits. */
export const chainOps = {
  add(chain: ChainSpec, type: EffectType): ChainSpec {
    return { ...chain, effects: [...chain.effects, defaultEffect(type)] };
  },
  remove(chain: ChainSpec, index: number): ChainSpec {
    return { ...chain, effects: chain.effects.filter((_, i) => i !== index) };
  },
  move(chain: ChainSpec, from: number, to: number): ChainSpec {
    if (from === to || from < 0 || to < 0 || from >= chain.effects.length || to >= chain.effects.length) return chain;
    const effects = [...chain.effects];
    const [item] = effects.splice(from, 1);
    effects.splice(to, 0, item!);
    return { ...chain, effects };
  },
  update(chain: ChainSpec, index: number, effect: EffectSpec): ChainSpec {
    return { ...chain, effects: chain.effects.map((e, i) => (i === index ? effect : e)) };
  },
};

/** Format a value for display next to a slider. */
export function formatParam(param: NumberParam | OptionalNumberParam, value: number): string {
  if (param.unit === " Hz") return formatHz(value);
  if (param.unit === "%" && param.key === "mix") return `${Math.round(value * 100)}%`;
  if (param.unit === "%") return `${value > 0 ? "+" : ""}${Math.round(value)}%`;
  if (param.unit === " st") return `${value > 0 ? "+" : ""}${value.toFixed(1)} st`;
  if (param.integer) return `${Math.round(value)}${param.unit}`;
  const digits = param.step >= 1 ? 0 : param.step >= 0.1 ? 1 : 2;
  return `${value.toFixed(digits)}${param.unit}`;
}

/** One-line summary of a block for compact lists. */
export function summarizeEffect(effect: EffectSpec): string {
  switch (effect.type) {
    case "pitchShift":
      return `${effect.semitones > 0 ? "+" : ""}${effect.semitones} st${effect.formantPercent == null ? ", formants follow" : `, formant ${effect.formantPercent > 0 ? "+" : ""}${effect.formantPercent}%`}`;
    case "formantShift":
      return `${effect.percent > 0 ? "+" : ""}${effect.percent}%`;
    case "filter":
      return `${FILTER_KINDS.find((k) => k.value === effect.kind)?.label ?? effect.kind} ${formatHz(effect.hz)}`;
    case "eq":
      return `${effect.bands.length} band${effect.bands.length === 1 ? "" : "s"}`;
    case "compressor":
      return `${effect.thresholdDb} dB, ${effect.ratio}:1`;
    case "gate":
      return `${effect.thresholdDb} dB`;
    case "distortion":
      return `${effect.kind}, +${effect.driveDb} dB`;
    case "bitcrush":
      return `${effect.bits} bit, ÷${effect.downsample}`;
    case "chorus":
      return `${effect.voices} voices`;
    case "flanger":
      return `${effect.rateHz} Hz`;
    case "delay":
      return `${Math.round(effect.timeMs)} ms`;
    case "reverb":
      return `room ${Math.round(effect.roomSize * 100)}%`;
    case "ringMod":
      return formatHz(effect.freqHz);
    case "vocoder":
      return `${effect.carrier}, ${effect.bands} bands`;
    case "autoTune":
      return `${NOTE_NAMES[effect.key] ?? "?"} ${effect.scale}`;
    case "subHarmonic":
      return `${Math.round(effect.amount * 100)}%`;
    case "tremolo":
      return `${effect.rateHz} Hz`;
    case "gain":
      return `${effect.db > 0 ? "+" : ""}${effect.db} dB`;
  }
}

/**
 * Rough algorithmic latency of a block in ms (used by the mock backend to fake
 * `audition_chain` results; the real value comes from the DSP crate).
 */
export function estimateEffectLatencyMs(effect: EffectSpec): number {
  switch (effect.type) {
    case "pitchShift":
    case "autoTune":
      return 10.7;
    case "formantShift":
      return 5.3;
    case "vocoder":
      return 2.7;
    default:
      return 0;
  }
}

/** Sum of block latencies (ms). */
export function estimateChainLatencyMs(chain: ChainSpec): number {
  return Math.round(chain.effects.reduce((ms, e) => ms + estimateEffectLatencyMs(e), 0) * 10) / 10;
}

/** Slider position (0..1) <-> value mapping, linear or logarithmic. */
export function toSliderPos(param: Pick<NumberParam, "min" | "max" | "log">, value: number): number {
  const v = Math.min(param.max, Math.max(param.min, value));
  if (param.log && param.min > 0) return Math.log(v / param.min) / Math.log(param.max / param.min);
  return (v - param.min) / (param.max - param.min);
}

/** Inverse of {@link toSliderPos}, snapped to the parameter's step. */
export function fromSliderPos(param: Pick<NumberParam, "min" | "max" | "log" | "step" | "integer">, pos: number): number {
  const p = Math.min(1, Math.max(0, pos));
  let v = param.log && param.min > 0 ? param.min * Math.pow(param.max / param.min, p) : param.min + p * (param.max - param.min);
  if (param.integer) v = Math.round(v);
  else if (param.step > 0) v = Math.round(v / param.step) * param.step;
  v = Math.min(param.max, Math.max(param.min, v));
  return Number(v.toFixed(4));
}
