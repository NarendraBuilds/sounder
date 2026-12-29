/**
 * IPC contract between the React UI and the Rust core (Tauri commands + events).
 *
 * THIS FILE IS THE SOURCE OF TRUTH for command names, argument names and return types.
 * Every entry in `commands` maps to a `#[tauri::command]` in `desktop/src-tauri` named in
 * snake_case, whose parameters are the camelCase argument keys converted to snake_case
 * (Tauri's default). Errors reject the promise with a `string` message.
 *
 * Types are generated from `crates/sounder-model` (`scripts/gen-bindings.sh`).
 *
 * Outside Tauri (plain `bun run dev` in a browser, and unit tests) calls are served by the
 * in-memory mock backend in `./mock.ts`, so the UI is fully usable without the Rust side.
 */
import type {
  AgentVoiceLines,
  AppState,
  AudioDevices,
  ChainSpec,
  Clip,
  ClipPage,
  ClipPatch,
  ClipQuery,
  Collection,
  DeckInfo,
  EngineStatus,
  ExploreFeed,
  FacetDef,
  FreesoundHit,
  FreesoundPage,
  Hotkey,
  HotkeyConflict,
  ImportOptions,
  ImportProgress,
  ImportResult,
  Meters,
  PairingInfo,
  PlaybackEvent,
  PlayOutcome,
  Preset,
  Profile,
  Settings,
  Toast,
  ToolStatus,
  UpdateInfo,
  UpdateProgress,
  UrlInspection,
  ValorantAgent,
  VoiceLineImportSummary,
  VoiceLineProgress,
  VolumeTarget,
} from "../bindings";

/** Argument and result types of every command. */
export interface Commands {
  // ---- app & settings ----
  get_app_state: { args: {}; result: AppState };
  /** Replace the whole settings document; applies audio/deck/hotkey changes live. */
  update_settings: { args: { settings: Settings }; result: AppState };

  // ---- audio ----
  list_audio_devices: { args: {}; result: AudioDevices };
  restart_audio: { args: {}; result: EngineStatus };
  set_fx_enabled: { args: { enabled: boolean }; result: null };
  set_mic_muted: { args: { muted: boolean }; result: null };
  set_volume: { args: { target: VolumeTarget; db: number }; result: null };
  /** UI push-to-talk button (same as the PTT hotkey). */
  set_ptt: { args: { held: boolean }; result: null };
  /** Hold to hear the dry voice (A/B). */
  set_ab_bypass: { args: { held: boolean }; result: null };
  open_sound_settings: { args: {}; result: null };

  // ---- voice presets ----
  list_presets: { args: {}; result: Preset[] };
  set_active_preset: { args: { presetId: string }; result: null };
  /** Create (empty id) or update a user preset. */
  save_preset: { args: { preset: Preset }; result: Preset };
  delete_preset: { args: { presetId: string }; result: null };
  /** Live-apply an unsaved chain while editing; `null` reverts to the active preset. Returns chain latency (ms). */
  audition_chain: { args: { chain: ChainSpec | null }; result: number };

  // ---- library ----
  get_taxonomy: { args: {}; result: FacetDef[] };
  query_clips: { args: { query: ClipQuery }; result: ClipPage };
  get_clip: { args: { clipId: string }; result: Clip };
  update_clip: { args: { clipId: string; patch: ClipPatch }; result: Clip };
  delete_clips: { args: { clipIds: string[] }; result: null };
  toggle_favorite: { args: { clipId: string }; result: Clip };
  reorder_favorites: { args: { clipIds: string[] }; result: null };
  /** Import local files (paths from the file dialog or drag & drop). */
  import_files: { args: { paths: string[]; options: ImportOptions }; result: ImportResult[] };
  /** Source waveform peaks (0..1), `buckets` points. */
  get_waveform: { args: { clipId: string; buckets: number }; result: number[] };
  export_pack: { args: { clipIds: string[]; path: string }; result: null };
  import_pack: { args: { path: string }; result: ImportResult[] };

  // ---- playback ----
  /** Play through the virtual mic (+ monitor). Subject to the spam guard and playback mode. */
  play_clip: { args: { clipId: string }; result: PlayOutcome };
  /** Pointer/key released (stops hold-to-play clips). */
  release_clip: { args: { clipId: string }; result: null };
  /** Audition in the monitor only — teammates never hear previews. Not rate-limited. */
  preview_clip: { args: { clipId: string }; result: null };
  stop_clip: { args: { clipId: string }; result: null };
  stop_all: { args: {}; result: null };
  panic: { args: {}; result: null };

  // ---- collections ----
  list_collections: { args: {}; result: Collection[] };
  /** Create (empty id) or update. */
  save_collection: { args: { collection: Collection }; result: Collection };
  delete_collection: { args: { collectionId: string }; result: null };
  add_to_collection: { args: { collectionId: string; clipIds: string[] }; result: Collection };
  remove_from_collection: { args: { collectionId: string; clipIds: string[] }; result: Collection };

  // ---- hotkeys & macros ----
  list_hotkeys: { args: {}; result: Hotkey[] };
  /** Create (empty id) or update; (re)registers the OS shortcut. Rejects if the OS refuses it. */
  save_hotkey: { args: { hotkey: Hotkey }; result: Hotkey };
  delete_hotkey: { args: { hotkeyId: string }; result: null };
  check_hotkey_conflicts: { args: { hotkey: Hotkey }; result: HotkeyConflict[] };
  /** Temporarily unregister all global shortcuts (while the user records a new one). */
  set_hotkeys_suspended: { args: { suspended: boolean }; result: null };

  // ---- game profiles ----
  list_profiles: { args: {}; result: Profile[] };
  save_profile: { args: { profile: Profile }; result: Profile };
  delete_profile: { args: { profileId: string }; result: null };
  /** Pin a profile (`null` = auto-detect from the foreground app). */
  pin_profile: { args: { profileId: string | null }; result: AppState };

  // ---- deck (Android) ----
  get_deck_info: { args: {}; result: DeckInfo };
  /** Opens a 5-minute pairing window and returns the QR/code. Starts the server if needed. */
  begin_pairing: { args: {}; result: PairingInfo };
  cancel_pairing: { args: {}; result: null };
  revoke_device: { args: { deviceId: string }; result: null };

  // ---- explore & import ----
  get_explore_feed: { args: { refresh: boolean }; result: ExploreFeed };
  get_valorant_agents: { args: {}; result: ValorantAgent[] };
  /** The agent's Valorant Wiki voice lines (cached 30 minutes; `refresh` refetches) with `clipId` set for lines already in the library. */
  get_agent_voice_lines: { args: { agentId: string; refresh: boolean }; result: AgentVoiceLines };
  /** The line's audio, fetched by the core (play it from a blob URL). */
  preview_voice_line: { args: { agentId: string; lineId: string }; result: ArrayBuffer };
  /** Download + import lines (two at a time, duplicates skipped). Emits `app://voice-line-import` per line. */
  import_voice_lines: { args: { agentId: string; lineIds: string[] }; result: VoiceLineImportSummary };
  /** Stop running `import_voice_lines` calls (unfinished lines come back `cancelled`). */
  cancel_voice_line_import: { args: {}; result: null };
  freesound_search: { args: { query: string; page: number }; result: FreesoundPage };
  import_freesound: { args: { hit: FreesoundHit; options: ImportOptions }; result: ImportResult };
  inspect_url: { args: { url: string }; result: UrlInspection };
  /** Download + import. Emits `app://import-progress`. */
  import_url: { args: { url: string; options: ImportOptions }; result: ImportResult };
  get_tool_status: { args: {}; result: ToolStatus };
  install_ytdlp: { args: {}; result: ToolStatus };
  /** Run whisper.cpp on the clip and store the transcript. */
  transcribe_clip: { args: { clipId: string }; result: Clip };

  // ---- updates ----
  /** Ask GitHub for a newer release; `null` when this is the latest version. */
  check_for_update: { args: {}; result: UpdateInfo | null };
  /** Download, verify and install the latest release, then restart. Emits `app://update`.
   *  Only settles if the install failed (the app restarts otherwise). */
  install_update: { args: {}; result: null };
}

export type CommandName = keyof Commands;

/** Events emitted by the Rust core. */
export interface Events {
  /** Full app state after settings/profile/engine/deck changes. */
  "app://state": AppState;
  /** Live meters, ~20 Hz while the window is visible. */
  "app://meters": Meters;
  "app://playback": PlaybackEvent;
  /** Library content changed (import, edit, delete, favorites, collections, hotkeys). Re-query. */
  "app://library-changed": { version: number };
  "app://toast": Toast;
  "app://import-progress": ImportProgress;
  /** Audio devices were added or removed (hotplug). */
  "app://devices": AudioDevices;
  /** App update download/install progress (`install_update`). */
  "app://update": UpdateProgress;
  /** One line of an `import_voice_lines` call finished. */
  "app://voice-line-import": VoiceLineProgress;
}

export type EventName = keyof Events;

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

type Backend = {
  invoke<K extends CommandName>(cmd: K, args: Commands[K]["args"]): Promise<Commands[K]["result"]>;
  listen<E extends EventName>(event: E, handler: (payload: Events[E]) => void): Promise<() => void>;
};

let backendPromise: Promise<Backend> | null = null;

async function loadBackend(): Promise<Backend> {
  if (isTauri()) {
    const [{ invoke }, { listen }] = await Promise.all([import("@tauri-apps/api/core"), import("@tauri-apps/api/event")]);
    return {
      invoke: (cmd, args) => invoke(cmd, args as Record<string, unknown>),
      listen: async (event, handler) => listen(event, (e) => handler(e.payload as never)),
    };
  }
  const { createMockBackend } = await import("./mock");
  return createMockBackend();
}

export function backend(): Promise<Backend> {
  backendPromise ??= loadBackend();
  return backendPromise;
}

/** Test hook: replace the backend (e.g. a fresh mock per test). */
export function setBackendForTests(b: Backend | null): void {
  backendPromise = b ? Promise.resolve(b) : null;
}

export type { Backend };

export async function call<K extends CommandName>(cmd: K, args: Commands[K]["args"]): Promise<Commands[K]["result"]> {
  return (await backend()).invoke(cmd, args);
}

export async function on<E extends EventName>(event: E, handler: (payload: Events[E]) => void): Promise<() => void> {
  return (await backend()).listen(event, handler);
}

/** Convenience wrappers (camelCase) — UI code should use these. */
export const api = {
  getAppState: () => call("get_app_state", {}),
  updateSettings: (settings: Settings) => call("update_settings", { settings }),

  listAudioDevices: () => call("list_audio_devices", {}),
  restartAudio: () => call("restart_audio", {}),
  setFxEnabled: (enabled: boolean) => call("set_fx_enabled", { enabled }),
  setMicMuted: (muted: boolean) => call("set_mic_muted", { muted }),
  setVolume: (target: VolumeTarget, db: number) => call("set_volume", { target, db }),
  setPtt: (held: boolean) => call("set_ptt", { held }),
  setAbBypass: (held: boolean) => call("set_ab_bypass", { held }),
  openSoundSettings: () => call("open_sound_settings", {}),

  listPresets: () => call("list_presets", {}),
  setActivePreset: (presetId: string) => call("set_active_preset", { presetId }),
  savePreset: (preset: Preset) => call("save_preset", { preset }),
  deletePreset: (presetId: string) => call("delete_preset", { presetId }),
  auditionChain: (chain: ChainSpec | null) => call("audition_chain", { chain }),

  getTaxonomy: () => call("get_taxonomy", {}),
  queryClips: (query: ClipQuery) => call("query_clips", { query }),
  getClip: (clipId: string) => call("get_clip", { clipId }),
  updateClip: (clipId: string, patch: ClipPatch) => call("update_clip", { clipId, patch }),
  deleteClips: (clipIds: string[]) => call("delete_clips", { clipIds }),
  toggleFavorite: (clipId: string) => call("toggle_favorite", { clipId }),
  reorderFavorites: (clipIds: string[]) => call("reorder_favorites", { clipIds }),
  importFiles: (paths: string[], options: ImportOptions) => call("import_files", { paths, options }),
  getWaveform: (clipId: string, buckets: number) => call("get_waveform", { clipId, buckets }),
  exportPack: (clipIds: string[], path: string) => call("export_pack", { clipIds, path }),
  importPack: (path: string) => call("import_pack", { path }),

  playClip: (clipId: string) => call("play_clip", { clipId }),
  releaseClip: (clipId: string) => call("release_clip", { clipId }),
  previewClip: (clipId: string) => call("preview_clip", { clipId }),
  stopClip: (clipId: string) => call("stop_clip", { clipId }),
  stopAll: () => call("stop_all", {}),
  panic: () => call("panic", {}),

  listCollections: () => call("list_collections", {}),
  saveCollection: (collection: Collection) => call("save_collection", { collection }),
  deleteCollection: (collectionId: string) => call("delete_collection", { collectionId }),
  addToCollection: (collectionId: string, clipIds: string[]) => call("add_to_collection", { collectionId, clipIds }),
  removeFromCollection: (collectionId: string, clipIds: string[]) =>
    call("remove_from_collection", { collectionId, clipIds }),

  listHotkeys: () => call("list_hotkeys", {}),
  saveHotkey: (hotkey: Hotkey) => call("save_hotkey", { hotkey }),
  deleteHotkey: (hotkeyId: string) => call("delete_hotkey", { hotkeyId }),
  checkHotkeyConflicts: (hotkey: Hotkey) => call("check_hotkey_conflicts", { hotkey }),
  setHotkeysSuspended: (suspended: boolean) => call("set_hotkeys_suspended", { suspended }),

  listProfiles: () => call("list_profiles", {}),
  saveProfile: (profile: Profile) => call("save_profile", { profile }),
  deleteProfile: (profileId: string) => call("delete_profile", { profileId }),
  pinProfile: (profileId: string | null) => call("pin_profile", { profileId }),

  getDeckInfo: () => call("get_deck_info", {}),
  beginPairing: () => call("begin_pairing", {}),
  cancelPairing: () => call("cancel_pairing", {}),
  revokeDevice: (deviceId: string) => call("revoke_device", { deviceId }),

  getExploreFeed: (refresh = false) => call("get_explore_feed", { refresh }),
  getValorantAgents: () => call("get_valorant_agents", {}),
  getAgentVoiceLines: (agentId: string, refresh = false) => call("get_agent_voice_lines", { agentId, refresh }),
  previewVoiceLine: (agentId: string, lineId: string) => call("preview_voice_line", { agentId, lineId }),
  importVoiceLines: (agentId: string, lineIds: string[]) => call("import_voice_lines", { agentId, lineIds }),
  cancelVoiceLineImport: () => call("cancel_voice_line_import", {}),
  freesoundSearch: (query: string, page = 1) => call("freesound_search", { query, page }),
  importFreesound: (hit: FreesoundHit, options: ImportOptions) => call("import_freesound", { hit, options }),
  inspectUrl: (url: string) => call("inspect_url", { url }),
  importUrl: (url: string, options: ImportOptions) => call("import_url", { url, options }),
  getToolStatus: () => call("get_tool_status", {}),
  installYtdlp: () => call("install_ytdlp", {}),
  transcribeClip: (clipId: string) => call("transcribe_clip", { clipId }),

  checkForUpdate: () => call("check_for_update", {}),
  installUpdate: () => call("install_update", {}),
};
