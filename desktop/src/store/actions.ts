/**
 * User actions shared by several views (top bar, tiles, deck, hotkeys…). Live controls update the
 * app state optimistically so the UI reacts instantly; the core's `app://state` echo (or a reload
 * on failure) settles the final value.
 */
import type { PlayOutcome, Settings, VolumeTarget } from "../bindings";
import { api } from "../lib/api";
import { formatDuration } from "../lib/format";
import { useApp } from "./app";
import { errorText, run } from "./run";
import { toast } from "./toasts";

/** Apply `mutate` to the local settings copy without saving (the command saves). */
function patchLocal(mutate: (s: Settings) => void): void {
  const state = useApp.getState().state;
  if (!state) return;
  const settings = structuredClone(state.settings);
  mutate(settings);
  useApp.getState().setState({ ...state, settings });
}

/** Run a live command after an optimistic local change; reload the real state if it fails. */
async function optimistic(mutate: (s: Settings) => void, task: () => Promise<unknown>, errorPrefix: string): Promise<boolean> {
  patchLocal(mutate);
  try {
    await task();
    return true;
  } catch (e) {
    toast("error", `${errorPrefix}: ${errorText(e)}`);
    await useApp.getState().load();
    return false;
  }
}

/** Voice FX on/off. */
export function setFxEnabled(enabled: boolean): Promise<boolean> {
  return optimistic((s) => void (s.voice.fxEnabled = enabled), () => api.setFxEnabled(enabled), "Couldn't toggle voice FX");
}

/** Mic mute. */
export function setMicMuted(muted: boolean): Promise<boolean> {
  return optimistic((s) => void (s.audio.micMuted = muted), () => api.setMicMuted(muted), "Couldn't change mic mute");
}

/** Bus volume (live). */
export function setVolume(target: VolumeTarget, db: number): Promise<boolean> {
  return optimistic(
    (s) => {
      if (target === "soundboard") s.audio.soundboardVolumeDb = db;
      else if (target === "voice") s.audio.voiceVolumeDb = db;
      else s.audio.monitorVolumeDb = db;
    },
    () => api.setVolume(target, db),
    "Couldn't change volume",
  );
}

/** Switch the active voice preset. */
export function setActivePreset(presetId: string): Promise<boolean> {
  return optimistic((s) => void (s.voice.activePresetId = presetId), () => api.setActivePreset(presetId), "Couldn't switch preset");
}

/** Pin a profile (`null` = auto-detect). */
export async function pinProfile(profileId: string | null): Promise<void> {
  const state = await run(api.pinProfile(profileId), { errorPrefix: "Couldn't switch profile" });
  if (state) useApp.getState().setState(state);
}

/** Toast explaining a play outcome that didn't start a clip. */
export function reportOutcome(outcome: PlayOutcome, clipName?: string): void {
  if (outcome.type === "rateLimited") {
    toast("warning", `Spam guard: wait ${formatDuration(Math.max(100, outcome.retryAfterMs))} before the next clip`);
  } else if (outcome.type === "blocked") {
    toast("warning", clipName ? `${clipName}: ${outcome.reason}` : outcome.reason);
  }
}

/** Play a clip through the virtual mic, reporting rate limits/blocks. */
export async function playClip(clipId: string, clipName?: string): Promise<PlayOutcome | undefined> {
  const outcome = await run(api.playClip(clipId), { errorPrefix: "Couldn't play" });
  if (outcome) reportOutcome(outcome, clipName);
  return outcome;
}

/** Pointer/key released over a clip (ends hold-to-play). */
export async function releaseClip(clipId: string): Promise<void> {
  await run(api.releaseClip(clipId), { silent: true });
}

/** Monitor-only audition. */
export async function previewClip(clipId: string): Promise<void> {
  await run(api.previewClip(clipId), { errorPrefix: "Preview failed" });
}

/** Stop one clip. */
export async function stopClip(clipId: string): Promise<void> {
  await run(api.stopClip(clipId));
}

/** Stop every clip. */
export async function stopAll(): Promise<void> {
  await run(api.stopAll());
}

/** Panic: stop all, bypass FX. */
export async function panic(): Promise<void> {
  await run(api.panic());
  await useApp.getState().load();
}
