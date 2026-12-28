/** Wires every core event (`Events` in api.ts) into the stores, and boots the initial data. */
import type { AppState } from "../bindings";
import { on } from "../lib/api";
import { useApp } from "./app";
import { useData } from "./data";
import { useLibrary } from "./library";
import { useImports, useMeters, usePlayback } from "./live";
import { useToasts } from "./toasts";
import { useUi } from "./ui";
import { useUpdates } from "./updates";

/** Does a state change alter which clips the library shows (profile → competitive, visibility toggles)? */
export function visibilityChanged(prev: AppState, next: AppState): boolean {
  const a = prev.settings.library;
  const b = next.settings.library;
  return (
    prev.activeProfileId !== next.activeProfileId ||
    a.showExplicit !== b.showExplicit ||
    a.showEarRape !== b.showEarRape ||
    a.showMisleadingInCompetitive !== b.showMisleadingInCompetitive
  );
}

/** Did a tool path (yt-dlp / ffmpeg / whisper) change, so the tool status must be re-checked? */
export function toolPathsChanged(prev: AppState, next: AppState): boolean {
  const a = prev.settings.integrations;
  const b = next.settings.integrations;
  return a.ytdlpPath !== b.ytdlpPath || a.ffmpegPath !== b.ffmpegPath || a.whisperCliPath !== b.whisperCliPath || a.whisperModelPath !== b.whisperModelPath;
}

/** Last state confirmed by the core (optimistic settings edits are skipped until saved). */
let confirmed: AppState | null = null;

/** React to app-state transitions however they arrive (event or command result). */
function onStateTransition(next: AppState | null, saving: boolean): void {
  if (saving || !next || next === confirmed) return;
  const prev = confirmed;
  confirmed = next;
  if (!prev) return;
  if (visibilityChanged(prev, next)) void useLibrary.getState().refresh();
  if (prev.settings.integrations.valorantApiEnabled !== next.settings.integrations.valorantApiEnabled) {
    void useData.getState().loadAgents();
  }
  if (toolPathsChanged(prev, next)) void useData.getState().loadTools();
  const ui = useUi.getState();
  if (ui.pairing && next.deck.pairedDevices.length > prev.deck.pairedDevices.length) ui.clearPairing();
}

/** Apply an `app://state` payload. */
export function applyAppState(next: AppState): void {
  useApp.getState().setState(next);
}

/**
 * Re-fetch everything that `app://library-changed` may have touched (presets and profiles too:
 * deleting a preset clears it from profiles and hotkeys).
 */
export async function onLibraryChanged(): Promise<void> {
  const lib = useLibrary.getState();
  const data = useData.getState();
  await Promise.all([lib.refresh(), lib.loadTaxonomy(), data.loadCollections(), data.loadHotkeys(), data.loadPresets(), data.loadProfiles()]);
}

/** Subscribe to all events (and the state-transition watcher). Resolves with an unsubscribe function. */
export async function subscribeAll(): Promise<() => void> {
  confirmed = useApp.getState().state;
  const unwatch = useApp.subscribe((s) => onStateTransition(s.state, s.saving));
  const offs = await Promise.all([
    on("app://state", applyAppState),
    on("app://meters", (meters) => useMeters.setState({ meters })),
    on("app://playback", (e) => usePlayback.getState().apply(e)),
    on("app://library-changed", () => void onLibraryChanged()),
    on("app://toast", (t) => void useToasts.getState().push(t.level, t.message)),
    on("app://import-progress", (p) => useImports.getState().set(p)),
    on("app://devices", (devices) => useApp.setState({ devices })),
    on("app://update", (p) => useUpdates.getState().setProgress(p)),
  ]);
  return () => {
    unwatch();
    offs.forEach((off) => off());
  };
}

/** Load the initial state and lists. */
export async function loadInitial(): Promise<void> {
  await useApp.getState().load();
  const lib = useLibrary.getState();
  await Promise.all([lib.loadTaxonomy(), useData.getState().loadAll(), useApp.getState().loadDevices()]);
  void useData.getState().loadAgents();
  void useData.getState().loadTools();
  await useLibrary.getState().refresh();
}
