import { afterEach, describe, expect, test } from "bun:test";
import { api } from "../src/lib/api";
import { useData } from "../src/store/data";
import { useLibrary } from "../src/store/library";
import { actAsync, boot, settle, shutdown } from "./helpers";

afterEach(shutdown);

describe("library change wiring", () => {
  test("a play refreshes a Recently played view (plays bump no version)", async () => {
    const h = await boot();
    const st = await api.getAppState();
    await api.updateSettings({ ...st.settings, playback: { ...st.settings.playback, spamGuard: { ...st.settings.playback.spamGuard, enabled: false } } });
    await actAsync(() => useLibrary.getState().setSort("recentlyPlayed"));
    await settle(5);
    const neverPlayed = h.mock.state.clips.find((c) => c.playCount === 0 && !c.misleading && c.contentRating === "clean")!;
    expect(useLibrary.getState().page?.clips[0]?.id).not.toBe(neverPlayed.id);

    await actAsync(() => api.playClip(neverPlayed.id));
    await settle(5);
    expect(useLibrary.getState().page?.clips[0]?.id).toBe(neverPlayed.id);
  });

  test("deleting a preset refreshes the profiles that used it", async () => {
    const h = await boot();
    const robot = (await api.listPresets()).find((p) => p.builtin)!;
    const copy = await api.savePreset(robot);
    const base = h.mock.state.profiles.find((p) => p.id === "pr_default")!;
    const profile = await api.saveProfile({ ...base, id: "", name: "Uses copy", builtin: false, presetId: copy.id });
    await actAsync(() => useData.getState().loadProfiles());
    expect(useData.getState().profiles.find((p) => p.id === profile.id)?.presetId).toBe(copy.id);

    // Not through the preset editor: any delete (another window, a deck) must reach the store.
    await actAsync(() => api.deletePreset(copy.id));
    await settle(5);
    expect(useData.getState().presets.some((p) => p.id === copy.id)).toBe(false);
    expect(useData.getState().profiles.find((p) => p.id === profile.id)?.presetId).toBeNull();
  });
});
