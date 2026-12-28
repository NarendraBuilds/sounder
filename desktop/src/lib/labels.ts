/** Display labels for model enums (single place so views stay consistent). */
import type { ContentRating, GateMode, IntegrationMode, License, LoudnessProfile, OverlapPolicy, PlaybackMode, UrlImportMethod } from "../bindings";

/** Option list for a select. */
export interface Option<T extends string> {
  value: T;
  label: string;
}

/** License labels. */
export const LICENSE_LABELS: Record<License, string> = {
  cc0: "CC0 (public domain)",
  ccBy: "CC BY (attribution required)",
  ccByNc: "CC BY-NC (non-commercial)",
  pixabay: "Pixabay license",
  generated: "Generated",
  personalUse: "Personal use",
  unknown: "Unknown",
};

/** Playback mode labels. */
export const PLAYBACK_MODE_LABELS: Record<PlaybackMode, string> = {
  playRestart: "Play / restart",
  playStop: "Play / stop",
  holdToPlay: "Hold to play",
  loop: "Loop (press again to stop)",
};

/** Overlap policy labels. */
export const OVERLAP_LABELS: Record<OverlapPolicy, string> = {
  overlap: "Overlap other clips",
  stopOthers: "Stop other clips",
  queue: "Queue after others",
};

/** Content rating labels. */
export const CONTENT_RATING_LABELS: Record<ContentRating, string> = {
  clean: "Clean",
  mild: "Mild",
  explicit: "Explicit",
};

/** Loudness profile labels. */
export const LOUDNESS_LABELS: Record<LoudnessProfile, string> = {
  normal: "Normal",
  loud: "Loud",
  earRape: "Ear-rape (distorted / extreme)",
};

/** Mic gate mode labels. */
export const GATE_MODE_LABELS: Record<GateMode, string> = {
  sounderPtt: "Push-to-talk (Sounder hotkey)",
  alwaysOpen: "Open mic (game handles PTT)",
  voiceActivity: "Voice activity",
};

/** Integration mode labels. */
export const INTEGRATION_MODE_LABELS: Record<IntegrationMode, string> = {
  api: "API",
  urlImport: "URL import",
  reference: "Reference only",
  unsupported: "Unsupported",
};

/** URL import method labels. */
export const URL_METHOD_LABELS: Record<UrlImportMethod, string> = {
  direct: "Direct download",
  myinstants: "MyInstants page",
  ytDlp: "yt-dlp",
  freesound: "Freesound API",
  unsupported: "Unsupported",
};

/** `Record<T, string>` → select options in declaration order. */
export function optionsOf<T extends string>(labels: Record<T, string>): Option<T>[] {
  return (Object.keys(labels) as T[]).map((value) => ({ value, label: labels[value] }));
}

/** First user-perceived character of `text` (emoji with modifiers stay intact). */
export function firstGrapheme(text: string): string {
  const t = text.trim();
  if (!t) return "";
  const Seg = (Intl as unknown as { Segmenter?: new (l?: string, o?: { granularity: "grapheme" }) => { segment(s: string): Iterable<{ segment: string }> } }).Segmenter;
  if (Seg) {
    for (const s of new Seg(undefined, { granularity: "grapheme" }).segment(t)) return s.segment;
  }
  return Array.from(t)[0] ?? "";
}
