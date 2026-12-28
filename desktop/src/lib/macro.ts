/** Metadata and helpers for macro steps (`MacroStep`) in the hotkey editor. */
import type { Hotkey, MacroStep, Trigger } from "../bindings";
import { FAVORITES_PAGE_ID } from "./deckPages";

/** Discriminant of a macro step. */
export type MacroStepType = MacroStep["type"];

/** Label/emoji/description for each step type. */
export const MACRO_STEPS: Record<MacroStepType, { label: string; emoji: string; description: string }> = {
  playClip: { label: "Play clip", emoji: "▶️", description: "Play a clip through the virtual mic" },
  stopClip: { label: "Stop clip", emoji: "⏹️", description: "Stop one clip" },
  playRandom: { label: "Play random from collection", emoji: "🎲", description: "Pick a random clip from a collection" },
  stopAll: { label: "Stop all clips", emoji: "⏹️", description: "Stop every playing clip" },
  setPreset: { label: "Set voice preset", emoji: "🎙️", description: "Switch the active voice preset" },
  toggleFx: { label: "Toggle voice FX", emoji: "✨", description: "Turn the voice changer on/off" },
  setFx: { label: "Set voice FX", emoji: "✨", description: "Force the voice changer on or off" },
  toggleMicMute: { label: "Toggle mic mute", emoji: "🎤", description: "Mute/unmute your mic" },
  setSoundboardVolume: { label: "Set soundboard volume", emoji: "🔊", description: "Set the clip bus level" },
  adjustSoundboardVolume: { label: "Adjust soundboard volume", emoji: "🔉", description: "Raise/lower the clip bus level" },
  wait: { label: "Wait", emoji: "⏱️", description: "Pause before the next step" },
  switchDeckPage: { label: "Switch deck page", emoji: "📱", description: "Show a page on the phone deck" },
};

/** Step types in menu order. */
export const MACRO_STEP_TYPES: MacroStepType[] = [
  "playClip",
  "stopClip",
  "playRandom",
  "stopAll",
  "setPreset",
  "toggleFx",
  "setFx",
  "toggleMicMute",
  "setSoundboardVolume",
  "adjustSoundboardVolume",
  "wait",
  "switchDeckPage",
];

/** A new step of `type` with sensible defaults (ids filled from the provided fallbacks). */
export function defaultStep(
  type: MacroStepType,
  fallback: { clipId?: string; collectionId?: string; presetId?: string; pageId?: string } = {},
): MacroStep {
  switch (type) {
    case "playClip":
      return { type, clipId: fallback.clipId ?? "" };
    case "stopClip":
      return { type, clipId: fallback.clipId ?? "" };
    case "playRandom":
      return { type, collectionId: fallback.collectionId ?? "" };
    case "stopAll":
      return { type };
    case "setPreset":
      return { type, presetId: fallback.presetId ?? "" };
    case "toggleFx":
      return { type };
    case "setFx":
      return { type, enabled: true };
    case "toggleMicMute":
      return { type };
    case "setSoundboardVolume":
      return { type, db: -3 };
    case "adjustSoundboardVolume":
      return { type, deltaDb: -3 };
    case "wait":
      return { type, ms: 250 };
    case "switchDeckPage":
      return { type, pageId: fallback.pageId ?? FAVORITES_PAGE_ID };
  }
}

/** Problems that make a step unsaveable (missing references, out-of-range numbers). */
export function stepError(step: MacroStep): string | null {
  switch (step.type) {
    case "playClip":
    case "stopClip":
      return step.clipId ? null : "Pick a clip";
    case "playRandom":
      return step.collectionId ? null : "Pick a collection";
    case "setPreset":
      return step.presetId ? null : "Pick a preset";
    case "switchDeckPage":
      return step.pageId.trim() ? null : "Enter a deck page";
    case "wait":
      return step.ms >= 0 && step.ms <= 60_000 ? null : "Wait must be 0–60000 ms";
    case "setSoundboardVolume":
      return step.db >= -60 && step.db <= 12 ? null : "Volume must be -60…+12 dB";
    case "adjustSoundboardVolume":
      return step.deltaDb >= -24 && step.deltaDb <= 24 ? null : "Change must be ±24 dB";
    default:
      return null;
  }
}

/** Short description of a hotkey's action for lists. */
export function describeSteps(steps: readonly MacroStep[], names: { clip?: (id: string) => string | undefined; preset?: (id: string) => string | undefined; collection?: (id: string) => string | undefined } = {}): string {
  if (steps.length === 0) return "No action";
  const parts = steps.map((s) => {
    switch (s.type) {
      case "playClip":
        return `Play ${names.clip?.(s.clipId) ?? "clip"}`;
      case "stopClip":
        return `Stop ${names.clip?.(s.clipId) ?? "clip"}`;
      case "playRandom":
        return `Random from ${names.collection?.(s.collectionId) ?? "collection"}`;
      case "setPreset":
        return `Preset ${names.preset?.(s.presetId) ?? s.presetId}`;
      case "setFx":
        return s.enabled ? "FX on" : "FX off";
      case "setSoundboardVolume":
        return `Soundboard ${s.db} dB`;
      case "adjustSoundboardVolume":
        return `Soundboard ${s.deltaDb > 0 ? "+" : ""}${s.deltaDb} dB`;
      case "wait":
        return `Wait ${s.ms} ms`;
      case "switchDeckPage":
        return `Deck page ${s.pageId}`;
      default:
        return MACRO_STEPS[s.type].label;
    }
  });
  return parts.join(" → ");
}

/** Default trigger for a new hotkey. */
export function defaultTrigger(type: Trigger["type"] = "shortcut", accelerator = ""): Trigger {
  switch (type) {
    case "shortcut":
      return { type, accelerator };
    case "doubleTap":
      return { type, accelerator, windowMs: 300 };
    case "chord":
      return { type, leader: accelerator, key: "", timeoutMs: 1000 };
  }
}

/** Convert a trigger to another type keeping the first accelerator. */
export function convertTrigger(trigger: Trigger, type: Trigger["type"]): Trigger {
  if (trigger.type === type) return trigger;
  const first = trigger.type === "chord" ? trigger.leader : trigger.accelerator;
  return defaultTrigger(type, first);
}

/** A blank hotkey for the editor. */
export function newHotkey(clipId?: string): Hotkey {
  return {
    id: "",
    name: "",
    enabled: true,
    profileId: null,
    trigger: defaultTrigger(),
    steps: clipId ? [{ type: "playClip", clipId }] : [],
  };
}

/** Clip ids referenced by `playClip` steps. */
export function hotkeyClipIds(hotkey: Hotkey): string[] {
  return hotkey.steps.flatMap((s) => (s.type === "playClip" ? [s.clipId] : []));
}
