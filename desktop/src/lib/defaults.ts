/**
 * Default values mirroring the `Default` impls in `sounder-model` (settings, clip settings,
 * import options). Used by the mock backend and as fallbacks in forms.
 */
import type { ClipPatch, ClipSettings, ImportOptions, License, Settings } from "../bindings";

/** Default deck server port (`DEFAULT_DECK_PORT`). */
export const DEFAULT_DECK_PORT = 47820;
/** Library loudness target (`DEFAULT_TARGET_LUFS`). */
export const DEFAULT_TARGET_LUFS = -16;
/** Output limiter ceiling (`DEFAULT_LIMITER_CEILING_DB`). */
export const DEFAULT_LIMITER_CEILING_DB = -1;
/** Default voice preset id. */
export const DEFAULT_PRESET_ID = "p_female_natural";
/** Default (non-game) profile id. */
export const DEFAULT_PROFILE_ID = "pr_default";
/** Built-in VALORANT profile id. */
export const VALORANT_PROFILE_ID = "pr_valorant";
/** Where to download VB-Audio Virtual Cable. */
export const VB_CABLE_URL = "https://vb-audio.com/Cable/";

/** `Settings::default()`. */
export function defaultSettings(): Settings {
  return {
    audio: {
      inputDevice: null,
      virtualOutputDevice: null,
      monitorDevice: null,
      noiseSuppression: true,
      micGainDb: 0,
      gateMode: "sounderPtt",
      vadThresholdDb: -45,
      gateReleaseMs: 150,
      monitorClips: true,
      monitorVoice: false,
      monitorVolumeDb: -6,
      soundboardVolumeDb: -3,
      voiceVolumeDb: 0,
      micMuted: false,
      duckingEnabled: false,
      duckingDb: 6,
      limiterCeilingDb: DEFAULT_LIMITER_CEILING_DB,
      allowLoudClips: false,
      bufferMs: 10,
    },
    voice: { fxEnabled: false, activePresetId: DEFAULT_PRESET_ID },
    playback: { maxPolyphony: 8, spamGuard: { enabled: true, minIntervalMs: 2000, maxPerMinute: 10 } },
    library: {
      targetLufs: DEFAULT_TARGET_LUFS,
      showExplicit: false,
      showEarRape: false,
      showMisleadingInCompetitive: false,
      autoTrimSilence: true,
      audioCacheMb: 256,
    },
    deck: { enabled: true, port: DEFAULT_DECK_PORT, serverName: null, favoritesPage: true, agentPages: true },
    hotkeys: {
      pushToTalk: "CapsLock",
      panic: "CommandOrControl+Shift+Backspace",
      toggleFx: "CommandOrControl+Shift+F",
      stopAll: "CommandOrControl+Shift+S",
      toggleMicMute: "CommandOrControl+Shift+M",
      abCompare: null,
      autoPressGamePtt: null,
    },
    integrations: {
      freesoundApiKey: null,
      ytdlpPath: null,
      ffmpegPath: null,
      whisperCliPath: null,
      whisperModelPath: null,
      valorantApiEnabled: false,
    },
    ui: {
      onboardingComplete: false,
      libraryView: "grid",
      tileSize: 112,
      pinnedProfileId: null,
      startMinimized: false,
      closeToTray: true,
      checkForUpdates: true,
      valorantLinesNoticeAccepted: false,
    },
  };
}

/** `ClipSettings::default()`. */
export function defaultClipSettings(): ClipSettings {
  return {
    volumeDb: 0,
    speed: 1,
    pitchSt: 0,
    startMs: 0,
    endMs: null,
    fadeInMs: 5,
    fadeOutMs: 10,
    playbackMode: "playRestart",
    overlap: "overlap",
    color: "#5b6cff",
    emoji: "🔊",
    applyVoiceFx: false,
  };
}

/** `ImportOptions::default()` with optional overrides. */
export function defaultImportOptions(overrides: Partial<ImportOptions> = {}): ImportOptions {
  return {
    name: null,
    tags: {},
    trimSilence: true,
    silenceThresholdDb: -50,
    normalize: true,
    sourceId: "local",
    sourceUrl: null,
    license: "personalUse" satisfies License,
    attribution: null,
    autoTag: true,
    emoji: null,
    color: null,
    ...overrides,
  };
}

/** A patch that changes nothing (every field `null`). */
export function emptyPatch(): ClipPatch {
  return {
    name: null,
    settings: null,
    contentRating: null,
    loudnessProfile: null,
    misleading: null,
    transcript: null,
    tags: null,
    provenance: null,
  };
}

/** Clip settings limits from the model docs (FR-3.3/3.4). */
export const CLIP_LIMITS = {
  volumeDb: { min: -24, max: 6 },
  speed: { min: 0.5, max: 2 },
  pitchSt: { min: -12, max: 12 },
  fadeMs: { min: 0, max: 2000 },
} as const;

/** Tile color palette offered in the clip editor. */
export const TILE_COLORS = [
  "#5b6cff",
  "#8b5cf6",
  "#ec4899",
  "#ef4444",
  "#f97316",
  "#f59e0b",
  "#eab308",
  "#22c55e",
  "#10b981",
  "#14b8a6",
  "#06b6d4",
  "#3b82f6",
  "#64748b",
  "#ff4655",
];
