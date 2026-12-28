/** Lists fetched from the core: presets, profiles, collections, hotkeys. */
import { create } from "zustand";
import type { Collection, Hotkey, Preset, Profile, ToolStatus, ValorantAgent } from "../bindings";
import { api } from "../lib/api";
import { bundledAgents } from "../lib/valorant";
import { run } from "./run";

interface DataStore {
  presets: Preset[];
  profiles: Profile[];
  collections: Collection[];
  hotkeys: Hotkey[];
  /** Valorant agents (from the core; the bundled list until loaded or if the call fails). */
  agents: ValorantAgent[];
  /** External tool status (yt-dlp/ffmpeg/whisper), `null` until loaded. */
  tools: ToolStatus | null;
  loadPresets(): Promise<void>;
  loadProfiles(): Promise<void>;
  loadCollections(): Promise<void>;
  loadHotkeys(): Promise<void>;
  loadAll(): Promise<void>;
  loadAgents(): Promise<void>;
  loadTools(): Promise<void>;
  /** Download/update yt-dlp, then store the new tool status. */
  installYtdlp(): Promise<void>;
}

/** Initial data store state (tests reset to it). */
export const initialData = {
  presets: [] as Preset[],
  profiles: [] as Profile[],
  collections: [] as Collection[],
  hotkeys: [] as Hotkey[],
  agents: bundledAgents(),
  tools: null as ToolStatus | null,
};

/** Lists fetched from the core (presets, profiles, collections, hotkeys, tool status…). */
export const useData = create<DataStore>()((set, get) => ({
  ...initialData,
  async loadPresets() {
    const presets = await run(api.listPresets());
    if (presets) set({ presets });
  },
  async loadProfiles() {
    const profiles = await run(api.listProfiles());
    if (profiles) set({ profiles });
  },
  async loadCollections() {
    const collections = await run(api.listCollections());
    if (collections) set({ collections });
  },
  async loadHotkeys() {
    const hotkeys = await run(api.listHotkeys());
    if (hotkeys) set({ hotkeys });
  },
  async loadAll() {
    const g = get();
    await Promise.all([g.loadPresets(), g.loadProfiles(), g.loadCollections(), g.loadHotkeys()]);
  },
  async loadAgents() {
    const agents = await run(api.getValorantAgents(), { silent: true });
    if (agents && agents.length) set({ agents });
  },
  async loadTools() {
    const tools = await run(api.getToolStatus(), { silent: true });
    if (tools) set({ tools });
  },
  async installYtdlp() {
    const tools = await run(api.installYtdlp(), { errorPrefix: "yt-dlp install failed" });
    if (tools) set({ tools });
  },
}));

/** The preset with `id`, if loaded. */
export function findPreset(presets: readonly Preset[], id: string | null | undefined): Preset | undefined {
  return id ? presets.find((p) => p.id === id) : undefined;
}
