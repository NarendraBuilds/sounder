/** App updates: Settings → Check for updates, the startup check, and install progress (`app://update`). */
import { create } from "zustand";
import type { UpdateInfo, UpdateProgress } from "../bindings";
import { api } from "../lib/api";
import { useApp } from "./app";
import { errorText } from "./run";
import { toast } from "./toasts";

/** Where the update flow is. */
export type UpdateStatus = "idle" | "checking" | "upToDate" | "available" | "installing" | "error";

interface UpdateStore {
  status: UpdateStatus;
  /** The newer release, once a check found one. */
  update: UpdateInfo | null;
  /** Latest `app://update` payload while installing. */
  progress: UpdateProgress | null;
  /** Why the last check or install failed. */
  error: string | null;
  /**
   * Ask GitHub for a newer release. `silent` (the startup check) skips failures and only
   * tells the user when there is something to install.
   */
  check(opts?: { silent?: boolean }): Promise<void>;
  /** Download and install the update found by {@link check}; the app restarts when it is done. */
  install(): Promise<void>;
  /** Apply an `app://update` payload. */
  setProgress(progress: UpdateProgress): void;
}

/** Initial update store state. */
export const initialUpdates = {
  status: "idle" as UpdateStatus,
  update: null as UpdateInfo | null,
  progress: null as UpdateProgress | null,
  error: null as string | null,
};

/** App update state. */
export const useUpdates = create<UpdateStore>()((set, get) => ({
  ...initialUpdates,
  async check({ silent = false } = {}) {
    const { status } = get();
    if (status === "checking" || status === "installing") return;
    set({ status: "checking", error: null });
    try {
      const update = await api.checkForUpdate();
      set({ status: update ? "available" : "upToDate", update });
      if (update && silent) toast("info", `Sounder ${update.version} is available. Install it from Settings → Interface & About.`);
    } catch (e) {
      // A failed background check isn't worth interrupting anyone for; the next one may work.
      set(silent ? { status: status === "available" ? "available" : "idle" } : { status: "error", error: errorText(e), update: null });
    }
  },
  async install() {
    if (get().status === "installing" || !get().update) return;
    set({ status: "installing", progress: null, error: null });
    try {
      await api.installUpdate();
      // Only the mock gets here: the real app has already restarted into the new version.
      set({ ...initialUpdates, status: "upToDate" });
    } catch (e) {
      set({ status: "available", progress: null, error: errorText(e) });
    }
  },
  setProgress(progress) {
    if (get().status === "installing") set({ progress });
  },
}));

/** Delay before the startup check, so it never competes with loading the library. */
export const STARTUP_CHECK_DELAY_MS = 5000;

/**
 * Check for updates once, `delayMs` after startup, if `ui.checkForUpdates` is on (at that time).
 * Returns a function cancelling the pending check.
 */
export function scheduleStartupUpdateCheck(delayMs = STARTUP_CHECK_DELAY_MS): () => void {
  const timer = setTimeout(() => {
    if (useApp.getState().state?.settings.ui.checkForUpdates) void useUpdates.getState().check({ silent: true });
  }, delayMs);
  return () => clearTimeout(timer);
}

/** Download progress as a 0–1 fraction (`null` while the size is unknown). */
export function progressFraction(p: UpdateProgress | null): number | null {
  if (!p) return null;
  if (p.phase === "installing") return 1;
  return p.total ? Math.min(1, p.downloaded / p.total) : null;
}
