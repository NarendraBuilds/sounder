/** Mock handlers: app state, settings, audio, voice presets and game profiles. */
import type { ChainSpec, EffectSpec, Preset, Profile, Settings } from "../../bindings";
import { DEFAULT_PRESET_ID } from "../defaults";
import { EFFECTS, estimateChainLatencyMs, type NumberParam, type OptionalNumberParam } from "../effects";
import { slugify } from "../format";
import type { MockState } from "./state";
import type { HandlerGroup } from "./types";

/** Reject settings documents the real core would refuse. */
function validateSettings(s: Settings): void {
  const a = s.audio;
  if (!(a.bufferMs >= 2 && a.bufferMs <= 200)) throw new Error("Buffer size must be between 2 and 200 ms");
  if (!(s.playback.maxPolyphony >= 1 && s.playback.maxPolyphony <= 32)) throw new Error("Polyphony must be between 1 and 32");
  if (!(s.deck.port >= 1024 && s.deck.port <= 65535)) throw new Error("Deck port must be between 1024 and 65535");
  if (!(s.library.targetLufs >= -40 && s.library.targetLufs <= -5)) throw new Error("Target loudness must be between -40 and -5 LUFS");
  if (!(a.limiterCeilingDb <= 0)) throw new Error("Limiter ceiling must be ≤ 0 dB");
  if (s.playback.spamGuard.maxPerMinute < 1) throw new Error("Spam guard needs at least 1 clip per minute");
}

/** Validate an effect block against the UI parameter ranges (the DSP fails on out-of-range values). */
export function validateEffect(effect: EffectSpec): void {
  const meta = EFFECTS[effect.type];
  if (!meta) throw new Error(`Unknown effect type`);
  for (const p of meta.params) {
    if (p.kind !== "number" && p.kind !== "optionalNumber") continue;
    const v = (effect as unknown as Record<string, unknown>)[p.key];
    if (p.kind === "optionalNumber" && v === null) continue;
    const range = p as NumberParam | OptionalNumberParam;
    if (typeof v !== "number" || !Number.isFinite(v) || v < range.min || v > range.max) {
      throw new Error(`${meta.label}: ${p.label} out of range (${range.min}…${range.max})`);
    }
  }
  if (effect.type === "eq" && effect.bands.length > 8) throw new Error("Parametric EQ supports up to 8 bands");
}

/** Reject chains the core would refuse (wet out of range, unknown or out-of-range parameters). */
export function validateChain(chain: ChainSpec): void {
  if (!(chain.wet >= 0 && chain.wet <= 1)) throw new Error("Wet must be between 0 and 1");
  if (!(chain.outputGainDb >= -24 && chain.outputGainDb <= 24)) throw new Error("Output gain must be ±24 dB");
  if (chain.effects.length > 16) throw new Error("A chain can have at most 16 effects");
  chain.effects.forEach(validateEffect);
}

type AppCommands =
  | "get_app_state"
  | "update_settings"
  | "list_audio_devices"
  | "restart_audio"
  | "set_fx_enabled"
  | "set_mic_muted"
  | "set_volume"
  | "set_ptt"
  | "set_ab_bypass"
  | "open_sound_settings"
  | "list_presets"
  | "set_active_preset"
  | "save_preset"
  | "delete_preset"
  | "audition_chain"
  | "list_profiles"
  | "save_profile"
  | "delete_profile"
  | "pin_profile";

/** Apply the active profile's preset (if it has one) after a profile change. */
function applyProfilePreset(s: MockState): void {
  const presetId = s.activeProfile().presetId;
  if (presetId && s.presets.some((p) => p.id === presetId)) s.settings.voice.activePresetId = presetId;
}

/** App state, settings, devices, presets, voice and profile handlers. */
export function appHandlers(s: MockState): HandlerGroup<AppCommands> {
  return {
    get_app_state: () => s.appState(),

    update_settings: async ({ settings }) => {
      validateSettings(settings);
      const prevPinned = s.settings.ui.pinnedProfileId;
      s.settings = structuredClone(settings);
      if (prevPinned !== settings.ui.pinnedProfileId) applyProfilePreset(s);
      s.saveSettings();
      await s.sleep(30);
      s.emitState();
      return s.appState();
    },

    list_audio_devices: () => s.devices(),

    restart_audio: async () => {
      await s.sleep(600);
      s.xruns = 0;
      s.emitState();
      const engine = s.engine();
      s.toast(engine.virtualOutputOk ? "success" : "warning", engine.virtualOutputOk ? "Audio engine restarted" : "Audio restarted without a virtual mic");
      return engine;
    },

    set_fx_enabled: ({ enabled }) => {
      s.settings.voice.fxEnabled = enabled;
      s.saveSettings();
      s.emitState();
      return null;
    },

    set_mic_muted: ({ muted }) => {
      s.settings.audio.micMuted = muted;
      s.saveSettings();
      s.emitState();
      return null;
    },

    set_volume: ({ target, db }) => {
      if (!Number.isFinite(db) || db < -60 || db > 12) throw new Error("Volume must be between -60 and +12 dB");
      if (target === "soundboard") s.settings.audio.soundboardVolumeDb = db;
      else if (target === "voice") s.settings.audio.voiceVolumeDb = db;
      else s.settings.audio.monitorVolumeDb = db;
      s.saveSettings();
      s.emitState();
      return null;
    },

    set_ptt: ({ held }) => {
      s.pttHeld = held;
      return null;
    },

    set_ab_bypass: ({ held }) => {
      s.abBypass = held;
      return null;
    },

    open_sound_settings: () => {
      s.toast("info", "Opening Windows Sound settings… (mock)");
      return null;
    },

    list_presets: () => structuredClone(s.presets),

    set_active_preset: ({ presetId }) => {
      if (!s.presets.some((p) => p.id === presetId)) throw new Error(`Unknown preset: ${presetId}`);
      s.settings.voice.activePresetId = presetId;
      s.auditionChain = null;
      s.saveSettings();
      s.emitState();
      return null;
    },

    save_preset: async ({ preset }) => {
      validateChain(preset.chain);
      const name = preset.name.trim();
      if (!name) throw new Error("Give the preset a name");
      await s.sleep(80);
      const existing = s.presets.find((p) => p.id === preset.id);
      if (!preset.id || !existing || existing.builtin) {
        const created: Preset = {
          ...structuredClone(preset),
          id: `p_user_${slugify(name).replace(/-/g, "_") || "preset"}_${s.newId("x").slice(2, 6)}`,
          name: existing?.builtin && existing.name === name ? `${name} (copy)` : name,
          builtin: false,
          requiresGpu: false,
        };
        s.presets.push(created);
        return structuredClone(created);
      }
      const updated: Preset = { ...structuredClone(preset), name, builtin: false };
      s.presets = s.presets.map((p) => (p.id === preset.id ? updated : p));
      if (s.settings.voice.activePresetId === preset.id) s.emitState();
      return structuredClone(updated);
    },

    delete_preset: ({ presetId }) => {
      const p = s.presets.find((x) => x.id === presetId);
      if (!p) throw new Error(`Unknown preset: ${presetId}`);
      if (p.builtin) throw new Error("Built-in presets can't be deleted");
      s.presets = s.presets.filter((x) => x.id !== presetId);
      if (s.settings.voice.activePresetId === presetId) {
        s.settings.voice.activePresetId = DEFAULT_PRESET_ID;
        s.saveSettings();
        s.emitState();
      }
      for (const prof of s.profiles) if (prof.presetId === presetId) prof.presetId = null;
      // Like the core: a preset (and profile) change is a library change.
      s.bumpLibrary();
      return null;
    },

    audition_chain: ({ chain }) => {
      if (chain) validateChain(chain);
      s.auditionChain = chain ? structuredClone(chain) : null;
      return estimateChainLatencyMs(chain ?? s.activePreset().chain);
    },

    list_profiles: () => structuredClone(s.profiles),

    save_profile: async ({ profile }) => {
      const name = profile.name.trim();
      if (!name) throw new Error("Give the profile a name");
      const exeNames = [...new Set(profile.exeNames.map((e) => e.trim()).filter(Boolean))];
      if (exeNames.some((e) => !/\.exe$/i.test(e))) throw new Error("Executable names must end in .exe");
      const presetId = profile.presetId?.trim() || null;
      if (presetId && !s.presets.some((p) => p.id === presetId)) throw new Error(`unknown preset ${presetId}`);
      await s.sleep(50);
      const existing = s.profiles.find((p) => p.id === profile.id);
      const saved: Profile = {
        ...structuredClone(profile),
        name,
        exeNames,
        presetId,
        id: existing ? profile.id : `pr_${slugify(name).replace(/-/g, "_") || "custom"}_${s.newId("x").slice(2, 6)}`,
        builtin: existing?.builtin ?? false,
      };
      if (existing) s.profiles = s.profiles.map((p) => (p.id === saved.id ? saved : p));
      else s.profiles.push(saved);
      s.emitState();
      return structuredClone(saved);
    },

    delete_profile: ({ profileId }) => {
      const p = s.profiles.find((x) => x.id === profileId);
      if (!p) throw new Error(`Unknown profile: ${profileId}`);
      if (p.builtin) throw new Error("Built-in profiles can't be deleted");
      s.profiles = s.profiles.filter((x) => x.id !== profileId);
      s.hotkeys = s.hotkeys.map((h) => (h.profileId === profileId ? { ...h, profileId: null } : h));
      if (s.settings.ui.pinnedProfileId === profileId) s.settings.ui.pinnedProfileId = null;
      s.saveSettings();
      s.emitState();
      return null;
    },

    pin_profile: ({ profileId }) => {
      if (profileId !== null && !s.profiles.some((p) => p.id === profileId)) throw new Error(`Unknown profile: ${profileId}`);
      s.settings.ui.pinnedProfileId = profileId;
      applyProfilePreset(s);
      s.saveSettings();
      s.emitState();
      return s.appState();
    },
  };
}
