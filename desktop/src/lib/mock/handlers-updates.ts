/** Mock handlers: app updates (`check_for_update`, and `install_update` with `app://update` progress). */
import type { UpdateInfo } from "../../bindings";
import type { MockState } from "./state";
import type { HandlerGroup } from "./types";

/** Size of the fake installer download, bytes. */
export const MOCK_UPDATE_BYTES = 8 * 1024 * 1024;
const MOCK_UPDATE_CHUNKS = 8;

/** A plausible release (`?update` in the browser demo). */
export function sampleUpdate(currentVersion = "0.1.0-mock"): UpdateInfo {
  return {
    version: "0.2.0",
    currentVersion,
    notes: "- Faster clip import\n- Fixed the deck reconnecting after sleep",
    date: "2027-01-15T12:00:00Z",
  };
}

/** Update check and install handlers. */
export function updateHandlers(s: MockState): HandlerGroup<"check_for_update" | "install_update"> {
  let installing = false;
  return {
    check_for_update: async () => {
      await s.sleep(400);
      if (s.updateCheckError) throw new Error(s.updateCheckError);
      return s.availableUpdate ? { ...s.availableUpdate, currentVersion: s.version } : null;
    },

    install_update: async () => {
      if (installing) throw new Error("An update is already being installed.");
      const update = s.availableUpdate;
      if (!update) throw new Error("Sounder is already up to date.");
      installing = true;
      try {
        s.emit("app://update", { phase: "downloading", downloaded: 0, total: null });
        for (let i = 1; i <= MOCK_UPDATE_CHUNKS; i++) {
          await s.sleep(150);
          s.emit("app://update", { phase: "downloading", downloaded: (MOCK_UPDATE_BYTES / MOCK_UPDATE_CHUNKS) * i, total: MOCK_UPDATE_BYTES });
        }
        if (s.updateInstallError) throw new Error(s.updateInstallError);
        s.emit("app://update", { phase: "installing", downloaded: MOCK_UPDATE_BYTES, total: MOCK_UPDATE_BYTES });
        await s.sleep(800);
        // The real app restarts into the new version and never answers; the mock carries on as it.
        s.version = update.version;
        s.availableUpdate = null;
        s.emitState();
        return null;
      } finally {
        installing = false;
      }
    },
  };
}
