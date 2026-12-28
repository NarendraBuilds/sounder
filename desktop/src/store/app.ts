/** App state (settings, engine, deck, active profile) and audio devices. */
import { create } from "zustand";
import type { AppState, AudioDevices, Settings } from "../bindings";
import { api } from "../lib/api";
import { errorText, run } from "./run";
import { toast } from "./toasts";

interface AppStore {
  state: AppState | null;
  devices: AudioDevices | null;
  loadError: string | null;
  /** A settings save is in flight (the state holds optimistic, unconfirmed values). */
  saving: boolean;
  /** Replace the state (from `app://state` or a command result). */
  setState(state: AppState): void;
  load(): Promise<void>;
  loadDevices(): Promise<void>;
  /**
   * Edit a copy of the settings and save the whole document (optimistic; reverts on error).
   * Resolves `true` when the backend accepted it.
   */
  updateSettings(mutate: (draft: Settings) => void): Promise<boolean>;
}

/** Initial app store state. */
export const initialApp = { state: null as AppState | null, devices: null as AudioDevices | null, loadError: null as string | null, saving: false };

let saveSeq = 0;

/** App state (settings, engine, deck, active profile), audio devices and settings saves. */
export const useApp = create<AppStore>()((set, get) => ({
  ...initialApp,
  setState(state) {
    set({ state });
  },
  async load() {
    try {
      const state = await api.getAppState();
      set({ state, loadError: null });
    } catch (e) {
      set({ loadError: errorText(e) });
    }
  },
  async loadDevices() {
    const devices = await run(api.listAudioDevices());
    if (devices) set({ devices });
  },
  async updateSettings(mutate) {
    const prev = get().state;
    if (!prev) return false;
    const draft = structuredClone(prev.settings);
    mutate(draft);
    const seq = ++saveSeq;
    set({ state: { ...prev, settings: draft }, saving: true });
    try {
      const next = await api.updateSettings(draft);
      if (seq === saveSeq) set({ state: next, saving: false });
      return true;
    } catch (e) {
      if (seq === saveSeq) set({ state: prev, saving: false });
      toast("error", `Settings not saved: ${errorText(e)}`);
      return false;
    }
  },
}));

/** Current settings (or `null` before the first load). */
export function useSettings(): Settings | null {
  return useApp((s) => s.state?.settings ?? null);
}
