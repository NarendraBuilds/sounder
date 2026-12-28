/** Navigation and cross-view UI intents (open the hotkey editor for a clip, open the URL import dialog…). */
import { create } from "zustand";
import type { Hotkey, PairingInfo } from "../bindings";
import { api } from "../lib/api";
import { run } from "./run";

/** Top-level views (sidebar entries). */
export type View = "library" | "voice" | "hotkeys" | "deck" | "explore" | "settings";

/** Settings sections. */
export type SettingsTab = "audio" | "library" | "profiles" | "integrations" | "ui";

interface UiStore {
  view: View;
  settingsTab: SettingsTab;
  /** Hotkey being edited in the Hotkeys view (`null` = none). */
  hotkeyDraft: Hotkey | null;
  /** URL waiting for the import confirm dialog. */
  importUrl: string | null;
  /** Open deck pairing window. */
  pairing: PairingInfo | null;
  setView(view: View): void;
  openSettings(tab: SettingsTab): void;
  editHotkey(hotkey: Hotkey | null): void;
  openImport(url: string | null): void;
  beginPairing(): Promise<void>;
  cancelPairing(): Promise<void>;
  /** Pairing finished or expired (no request to the core). */
  clearPairing(): void;
}

/** Initial UI store state. */
export const initialUi = {
  view: "library" as View,
  settingsTab: "audio" as SettingsTab,
  hotkeyDraft: null as Hotkey | null,
  importUrl: null as string | null,
  pairing: null as PairingInfo | null,
};

/** Navigation and cross-view UI intents. */
export const useUi = create<UiStore>()((set, get) => ({
  ...initialUi,
  setView(view) {
    set({ view });
  },
  openSettings(tab) {
    set({ view: "settings", settingsTab: tab });
  },
  editHotkey(hotkey) {
    set(hotkey ? { hotkeyDraft: hotkey, view: "hotkeys" } : { hotkeyDraft: null });
  },
  openImport(url) {
    set({ importUrl: url });
  },
  async beginPairing() {
    const info = await run(api.beginPairing(), { errorPrefix: "Couldn't start pairing" });
    if (info) set({ pairing: info });
  },
  async cancelPairing() {
    if (!get().pairing) return;
    set({ pairing: null });
    await run(api.cancelPairing());
  },
  clearPairing() {
    set({ pairing: null });
  },
}));
