/** High-frequency live data: meters, playback voices and import progress. */
import { create } from "zustand";
import type { ImportProgress, Meters, PlaybackEvent } from "../bindings";

interface MetersStore {
  meters: Meters | null;
}

/** Latest meter frame (kept out of other stores to limit re-renders). */
export const useMeters = create<MetersStore>()(() => ({ meters: null }));

interface PlaybackStore {
  /** Sounding voices by voice id. */
  voices: Record<number, PlaybackEvent>;
  /** Voices waiting in the queue, in queue order (one entry per queued voice). */
  queued: PlaybackEvent[];
  apply(e: PlaybackEvent): void;
  clear(): void;
}

/** Sounding clip voices, from playback events. */
export const usePlayback = create<PlaybackStore>()((set) => ({
  voices: {},
  queued: [],
  apply(e) {
    set((s) => {
      if (e.state === "queued") return s.queued.some((q) => q.voiceId === e.voiceId) ? s : { queued: [...s.queued, e] };
      const voices = { ...s.voices };
      if (e.state === "playing") voices[e.voiceId] = e;
      else delete voices[e.voiceId];
      // A queued voice keeps its id when it starts, and a dropped one (stop all, panic, stop
      // others) reports `stopped` with it.
      const queued = s.queued.some((q) => q.voiceId === e.voiceId) ? s.queued.filter((q) => q.voiceId !== e.voiceId) : s.queued;
      return { voices, queued };
    });
  },
  clear() {
    set({ voices: {}, queued: [] });
  },
}));

/** Most recent sounding voice of a clip (for tile progress), or `null`. */
export function useClipVoice(clipId: string): PlaybackEvent | null {
  return usePlayback((s) => {
    let best: PlaybackEvent | null = null;
    for (const v of Object.values(s.voices)) if (v.clipId === clipId && (!best || v.voiceId > best.voiceId)) best = v;
    return best;
  });
}

interface ImportStore {
  progress: Record<string, ImportProgress>;
  set(p: ImportProgress): void;
  clear(input: string): void;
}

/** Import progress keyed by import input (URL or path). */
export const useImports = create<ImportStore>()((set) => ({
  progress: {},
  set(p) {
    set((s) => ({ progress: { ...s.progress, [p.input]: p } }));
  },
  clear(input) {
    set((s) => {
      const progress = { ...s.progress };
      delete progress[input];
      return { progress };
    });
  },
}));
