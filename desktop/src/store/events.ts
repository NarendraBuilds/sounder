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
import { useVoiceLineImports } from "./voiceLines";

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

/**
 * Record a library version from `app://library-changed` in the app state. The core sends no
 * `app://state` for library edits, and views key their refetches on `state.libraryVersion`
 * (agent counts, credits, the voice-line panel's Added marks).
 */
export function applyLibraryVersion(version: number): void {
  const app = useApp.getState();
  const s = app.state;
  if (!s || version <= s.libraryVersion) return;
  useApp.setState({ state: { ...s, libraryVersion: version } });
}

/** Minimum time between two library refetches while changes keep coming (bulk imports). */
let refreshGapMs = 200;
/** Newest version announced by `app://library-changed` (applied when its refetch starts). */
let latestVersion = 0;
let refreshing: Promise<void> | null = null;
let refreshAgain = false;

/** Change the gap between coalesced library refetches (tests use 0). */
export function setLibraryRefreshGap(ms: number): void {
  refreshGapMs = ms;
}

/**
 * Handle `app://library-changed`, coalesced: the first change refetches at once; changes that
 * arrive while that runs (a bulk voice-line add changes the library once per line) share one more refetch,
 * started at least {@link refreshGapMs} after the previous one.
 */
export function libraryChanged(version: number): Promise<void> {
  latestVersion = Math.max(latestVersion, version);
  if (refreshing) {
    refreshAgain = true;
    return refreshing;
  }
  const gen = refreshGen;
  const run = (async () => {
    try {
      do {
        refreshAgain = false;
        const started = Date.now();
        applyLibraryVersion(latestVersion);
        await onLibraryChanged();
        const wait = refreshGapMs - (Date.now() - started);
        if (refreshAgain && wait > 0) await new Promise((resolve) => setTimeout(resolve, wait));
      } while (refreshAgain && gen === refreshGen);
    } finally {
      if (gen === refreshGen) refreshing = null;
    }
  })();
  refreshing = run;
  return run;
}

/** Bumped by {@link subscribeAll}: a refetch loop of an earlier subscription stops and is forgotten. */
let refreshGen = 0;

function resetLibraryRefresh(): void {
  refreshGen += 1;
  refreshing = null;
  refreshAgain = false;
  latestVersion = 0;
}

/** Subscribe to all events (and the state-transition watcher). Resolves with an unsubscribe function. */
export async function subscribeAll(): Promise<() => void> {
  confirmed = useApp.getState().state;
  resetLibraryRefresh();
  const unwatch = useApp.subscribe((s) => onStateTransition(s.state, s.saving));
  const offs = await Promise.all([
    on("app://state", applyAppState),
    on("app://meters", (meters) => useMeters.setState({ meters })),
    on("app://playback", (e) => usePlayback.getState().apply(e)),
    on("app://library-changed", (p) => void libraryChanged(p.version)),
    on("app://voice-line-import", (p) => useVoiceLineImports.getState().apply(p.agentId, p.result)),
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
