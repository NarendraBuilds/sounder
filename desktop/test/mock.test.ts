import { afterEach, describe, expect, test } from "bun:test";
import type { Clip, ClipQuery, Hotkey } from "../src/bindings";
import { emptyQuery } from "../src/lib/facets";
import { createMockBackend, type MockBackend } from "../src/lib/mock";
import { BUILTIN_PRESET_IDS } from "../src/lib/mock/presets";
import { PAIR_ALPHABET } from "../src/lib/mock/handlers-deck";
import { defaultImportOptions } from "../src/lib/defaults";
import { addClip, MAX_QUERY_LIMIT } from "../src/lib/mock/handlers-library";
import { creditsQuery } from "../src/views/explore/Credits";

let mock: MockBackend;

function make(opts: Parameters<typeof createMockBackend>[0] = {}): MockBackend {
  mock = createMockBackend({ persist: false, meters: false, delayScale: 0, autoPairAfterMs: null, foregroundProfileId: "pr_default", ...opts });
  return mock;
}

afterEach(() => mock?.dispose());

function q(over: Partial<ClipQuery>): ClipQuery {
  return { ...emptyQuery(), ...over };
}

async function query(over: Partial<ClipQuery>) {
  return mock.invoke("query_clips", { query: q(over) });
}

async function clipByName(name: string): Promise<Clip> {
  const page = await mock.invoke("query_clips", { query: q({ visibility: { showExplicit: true, showEarRape: true, hideMisleading: false } }) });
  const c = page.clips.find((x) => x.name === name);
  if (!c) throw new Error(`seed clip missing: ${name}`);
  return c;
}

describe("mock seed data", () => {
  test("has ~60+ clips across every stored facet, all 18 built-in presets, profiles, hotkeys and collections", async () => {
    make();
    const all = mock.state.clips;
    expect(all.length).toBeGreaterThanOrEqual(60);
    const tax = await mock.invoke("get_taxonomy", {});
    for (const facet of ["category", "memeType", "mood", "agent", "role", "lineType", "language", "era", "custom"] as const) {
      expect(all.some((c) => (c.tags[facet]?.length ?? 0) > 0)).toBe(true);
    }
    const memeTypes = tax.find((d) => d.facet === "memeType")!.values.map((v) => v.id);
    for (const mt of memeTypes) expect(all.some((c) => c.tags.memeType?.includes(mt))).toBe(true);

    const presets = await mock.invoke("list_presets", {});
    expect(presets.filter((p) => p.builtin).map((p) => p.id).sort()).toEqual([...BUILTIN_PRESET_IDS].sort());
    expect(BUILTIN_PRESET_IDS.length).toBe(18);
    expect((await mock.invoke("list_profiles", {})).some((p) => p.id === "pr_valorant" && p.competitive)).toBe(true);
    expect((await mock.invoke("list_hotkeys", {})).length).toBeGreaterThan(4);
    const cols = await mock.invoke("list_collections", {});
    expect(cols.some((c) => c.kind.type === "manual")).toBe(true);
    expect(cols.some((c) => c.kind.type === "smart")).toBe(true);
  });
});

describe("mock query semantics", () => {
  test("OR within a facet, AND across facets", async () => {
    make();
    const reaction = await query({ facets: { memeType: ["reaction"] } });
    const fail = await query({ facets: { memeType: ["fail-sad"] } });
    const either = await query({ facets: { memeType: ["reaction", "fail-sad"] } });
    const ids = new Set([...reaction.clips, ...fail.clips].map((c) => c.id));
    expect(either.total).toBe(ids.size);
    expect(either.total).toBeGreaterThan(reaction.total);

    const reactionSad = await query({ facets: { memeType: ["reaction", "fail-sad"], mood: ["sad"] } });
    expect(reactionSad.total).toBeGreaterThan(0);
    expect(reactionSad.total).toBeLessThan(either.total);
    for (const c of reactionSad.clips) {
      expect(c.tags.mood).toContain("sad");
      expect(c.tags.memeType!.some((m) => m === "reaction" || m === "fail-sad")).toBe(true);
    }
  });

  test("facet counts ignore the facet's own selection but apply the others", async () => {
    make();
    const page = await query({ facets: { category: ["valorant"], agent: ["jett"] } });
    expect(page.clips.every((c) => c.tags.agent?.includes("jett"))).toBe(true);
    // agent counts: every valorant clip's agents, not only jett
    const agentCounts = page.facetCounts.agent!;
    expect(agentCounts.jett).toBe(page.total);
    expect(agentCounts.phoenix).toBeGreaterThan(0);
    // category counts are restricted by the agent selection
    const catCounts = page.facetCounts.category!;
    expect(catCounts.valorant).toBe(page.total);
    expect(catCounts.memes ?? 0).toBe(0);
  });

  test("fuzzy text matches names, transcripts, tags and typo-tolerant subsequences", async () => {
    make();
    expect((await query({ text: "vine boom" })).clips[0]!.name).toBe("Vine Boom");
    expect((await query({ text: "vnboom" })).clips.map((c) => c.name)).toContain("Vine Boom");
    expect((await query({ text: "hellfire" })).clips.map((c) => c.name)).toContain("Brimstone – Prepare for Hellfire");
    expect((await query({ text: "jett" })).clips.every((c) => c.tags.agent?.includes("jett") || c.name.toLowerCase().includes("jett"))).toBe(true);
    expect((await query({ text: "zzzzqqq" })).total).toBe(0);
  });

  test("sorts", async () => {
    make();
    const byName = (await query({ sort: "name" })).clips.map((c) => c.name);
    expect(byName).toEqual([...byName].sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base", numeric: true })));
    const most = (await query({ sort: "mostPlayed" })).clips;
    expect(most[0]!.name).toBe("Vine Boom");
    const dur = (await query({ sort: "duration" })).clips.map((c) => c.durationMs);
    expect(dur).toEqual([...dur].sort((a, b) => a - b));
    const fav = (await query({ sort: "favoriteOrder" })).clips;
    const favCount = mock.state.clips.filter((c) => c.isFavorite).length;
    expect(fav.slice(0, favCount).every((c) => c.isFavorite)).toBe(true);
    expect(fav.slice(0, favCount).map((c) => c.favoriteOrder)).toEqual([...Array(favCount).keys()]);
    const recent = (await query({ sort: "recentlyAdded" })).clips.map((c) => c.createdAt);
    expect(recent).toEqual([...recent].sort((a, b) => b - a));
  });

  test("visibility hides explicit, ear-rape and (in competitive profiles) misleading clips", async () => {
    make();
    const names = (await query({})).clips.map((c) => c.name);
    expect(names).not.toContain("Oh Hell Nah");
    expect(names).not.toContain("Bass-Boosted Bruh");
    expect(names).toContain("Spike Beeping (fake)");
    await mock.invoke("pin_profile", { profileId: "pr_valorant" });
    const comp = (await query({})).clips.map((c) => c.name);
    expect(comp).not.toContain("Spike Beeping (fake)");
    const override = await query({ visibility: { showExplicit: true, showEarRape: true, hideMisleading: false } });
    expect(override.clips.map((c) => c.name)).toEqual(expect.arrayContaining(["Oh Hell Nah", "Bass-Boosted Bruh", "Spike Beeping (fake)"]));
  });

  test("collections: manual order and smart queries; paging", async () => {
    make();
    const clutch = await query({ collectionId: "col_clutch" });
    expect(clutch.clips.map((c) => c.name)).toEqual(["Ace!", "Let's Gooo", "Airhorn", "Jett – Watch This", "Victory"]);
    const smart = await query({ collectionId: "col_short_hype" });
    expect(smart.total).toBeGreaterThan(0);
    for (const c of smart.clips) {
      expect(c.tags.mood).toContain("hype");
      expect(c.durationMs).toBeLessThan(3000);
    }
    expect((await query({ collectionId: "nope" })).total).toBe(0);
    const page = await query({ sort: "name", limit: 10, offset: 5 });
    const full = await query({ sort: "name" });
    expect(page.clips.map((c) => c.id)).toEqual(full.clips.slice(5, 15).map((c) => c.id));
    expect(page.total).toBe(full.total);
  });

  test("derived status facet: favorites and has-hotkey", async () => {
    make();
    const favs = await query({ facets: { status: ["favorite"] } });
    expect(favs.clips.every((c) => c.isFavorite)).toBe(true);
    const hk = await query({ facets: { status: ["has-hotkey"] } });
    expect(hk.clips.map((c) => c.name)).toContain("Vine Boom");
  });
});

describe("mock library mutations", () => {
  test("update_clip applies a patch and bumps the library version", async () => {
    make();
    const versions: number[] = [];
    await mock.listen("app://library-changed", (p) => versions.push(p.version));
    const clip = await clipByName("Bruh");
    const updated = await mock.invoke("update_clip", {
      clipId: clip.id,
      patch: { name: "Bruh 2", settings: { ...clip.settings, speed: 2 }, contentRating: null, loudnessProfile: null, misleading: null, transcript: null, tags: { mood: ["sad"] }, provenance: null },
    });
    expect(updated.name).toBe("Bruh 2");
    expect(updated.tags.mood).toEqual(["sad"]);
    expect(updated.tags.memeType).toEqual(clip.tags.memeType);
    expect(updated.durationMs).toBeLessThan(clip.durationMs);
    await Promise.resolve();
    expect(versions.length).toBe(1);
    await expect(mock.invoke("update_clip", { clipId: clip.id, patch: { name: null, settings: { ...clip.settings, volumeDb: 40 }, contentRating: null, loudnessProfile: null, misleading: null, transcript: null, tags: null, provenance: null } })).rejects.toContain("Volume");
  });

  test("query_clips clamps explicit limits like the core; null is unpaged", async () => {
    make();
    for (let i = 0; i < 520; i++) addClip(mock.state, { name: `Credit ${i}`, durationMs: 500, tags: {}, provenance: { sourceId: "freesound", sourceUrl: null, license: "ccBy", attribution: `by ${i}`, importedAt: 0 } });
    const attributed = mock.state.clips.filter((c) => c.provenance?.license === "ccBy" || c.provenance?.license === "ccByNc").length;
    expect(attributed).toBeGreaterThan(MAX_QUERY_LIMIT);
    const all = { ...creditsQuery(), limit: 1000 };
    expect((await mock.invoke("query_clips", { query: all })).clips.length).toBe(MAX_QUERY_LIMIT);
    expect((await mock.invoke("query_clips", { query: creditsQuery() })).clips.length).toBe(attributed);
  });

  test("favorites toggle + reorder", async () => {
    make();
    const clip = await clipByName("Mario Coin");
    const fav = await mock.invoke("toggle_favorite", { clipId: clip.id });
    expect(fav.isFavorite).toBe(true);
    const favIds = (await query({ sort: "favoriteOrder", facets: { status: ["favorite"] } })).clips.map((c) => c.id);
    expect(favIds[favIds.length - 1]).toBe(clip.id);
    await mock.invoke("reorder_favorites", { clipIds: [clip.id] });
    expect((await query({ sort: "favoriteOrder" })).clips[0]!.id).toBe(clip.id);
    expect((await mock.invoke("toggle_favorite", { clipId: clip.id })).isFavorite).toBe(false);
  });

  test("import_files accepts audio, rejects opus/unknown, and delete_clips cleans references", async () => {
    make();
    const before = mock.state.clips.length;
    const res = await mock.invoke("import_files", { paths: ["C:\\a\\my_cool_sound.mp3", "C:\\a\\voice.opus", "C:\\a\\notes.txt"], options: defaultImportOptions() });
    expect(res[0]!.clip?.name).toBe("My Cool Sound");
    expect(res[1]!.error).toContain("Opus");
    expect(res[2]!.error).toContain("Unsupported");
    expect(mock.state.clips.length).toBe(before + 1);
    const vine = await clipByName("Vine Boom");
    await mock.invoke("delete_clips", { clipIds: [vine.id] });
    expect(mock.state.hotkeys.some((h) => h.id === "hk_vine")).toBe(false);
    await expect(mock.invoke("get_clip", { clipId: vine.id })).rejects.toContain("not found");
  });

  test("collections add/remove; smart collections reject manual adds", async () => {
    make();
    const coin = await clipByName("Mario Coin");
    const col = await mock.invoke("add_to_collection", { collectionId: "col_roast", clipIds: [coin.id] });
    expect(col.kind.type === "manual" && col.kind.clipIds.includes(coin.id)).toBe(true);
    await expect(mock.invoke("add_to_collection", { collectionId: "col_short_hype", clipIds: [coin.id] })).rejects.toContain("Smart");
    const created = await mock.invoke("save_collection", { collection: { id: "", name: "New", emoji: "📁", sort: 0, onDeck: false, kind: { type: "manual", clipIds: [] } } });
    expect(created.id).not.toBe("");
  });

  test("transcribe requires whisper", async () => {
    make();
    const clip = await clipByName("Mario Coin");
    await expect(mock.invoke("transcribe_clip", { clipId: clip.id })).rejects.toContain("whisper");
    const st = await mock.invoke("get_app_state", {});
    await mock.invoke("update_settings", { settings: { ...st.settings, integrations: { ...st.settings.integrations, whisperCliPath: "w.exe", whisperModelPath: "m.bin" } } });
    expect((await mock.invoke("transcribe_clip", { clipId: clip.id })).transcript).toBeTruthy();
  });
});

describe("mock playback", () => {
  test("play emits playing events, respects the spam guard, and playStop toggles", async () => {
    make();
    const events: string[] = [];
    await mock.listen("app://playback", (e) => events.push(`${e.state}:${e.clipId}`));
    const vine = await clipByName("Vine Boom");
    const out = await mock.invoke("play_clip", { clipId: vine.id });
    expect(out.type).toBe("started");
    const again = await mock.invoke("play_clip", { clipId: (await clipByName("Bruh")).id });
    expect(again.type).toBe("rateLimited");
    if (again.type === "rateLimited") expect(again.retryAfterMs).toBeGreaterThan(0);
    await Promise.resolve();
    expect(events).toContain(`playing:${vine.id}`);

    const st = await mock.invoke("get_app_state", {});
    await mock.invoke("update_settings", { settings: { ...st.settings, playback: { ...st.settings.playback, spamGuard: { ...st.settings.playback.spamGuard, enabled: false } } } });
    const think = await clipByName("Think Music");
    expect((await mock.invoke("play_clip", { clipId: think.id })).type).toBe("started");
    expect((await mock.invoke("play_clip", { clipId: think.id })).type).toBe("stopped");
    await mock.invoke("stop_all", {});
    expect(mock.state.voices.size).toBe(0);
  });

  test("hold-to-play stops on release; misleading clips are blocked in competitive profiles", async () => {
    make({ foregroundProfileId: "pr_valorant" });
    const clip = await clipByName("Airhorn");
    await mock.invoke("update_clip", { clipId: clip.id, patch: { name: null, settings: { ...clip.settings, playbackMode: "holdToPlay" }, contentRating: null, loudnessProfile: null, misleading: null, transcript: null, tags: null, provenance: null } });
    expect((await mock.invoke("play_clip", { clipId: clip.id })).type).toBe("started");
    await mock.invoke("release_clip", { clipId: clip.id });
    expect(mock.state.voices.size).toBe(0);
    const spike = await clipByName("Spike Beeping (fake)");
    const out = await mock.invoke("play_clip", { clipId: spike.id });
    expect(out.type).toBe("blocked");
  });

  test("plays tell the UI once per coalescing window without bumping the version", async () => {
    make();
    const st = await mock.invoke("get_app_state", {});
    await mock.invoke("update_settings", { settings: { ...st.settings, playback: { ...st.settings.playback, spamGuard: { ...st.settings.playback.spamGuard, enabled: false } } } });
    const versions: number[] = [];
    await mock.listen("app://library-changed", (p) => versions.push(p.version));
    const before = mock.state.libraryVersion;
    await mock.invoke("play_clip", { clipId: (await clipByName("Vine Boom")).id });
    await mock.invoke("play_clip", { clipId: (await clipByName("Bruh")).id });
    await mock.invoke("preview_clip", { clipId: (await clipByName("Airhorn")).id });
    expect(versions).toEqual([]);
    await new Promise((r) => setTimeout(r, 5));
    expect(versions).toEqual([before]);
    expect(mock.state.libraryVersion).toBe(before);
    // Recents reflect the plays when the UI refetches.
    const recent = await query({ sort: "recentlyPlayed", limit: 2 });
    expect(recent.clips.map((c) => c.name).sort()).toEqual(["Bruh", "Vine Boom"]);
  });

  test("panic stops everything and disables FX", async () => {
    make();
    await mock.invoke("set_fx_enabled", { enabled: true });
    await mock.invoke("play_clip", { clipId: (await clipByName("Vine Boom")).id });
    await mock.invoke("panic", {});
    expect(mock.state.voices.size).toBe(0);
    expect((await mock.invoke("get_app_state", {})).settings.voice.fxEnabled).toBe(false);
  });
});

describe("mock hotkeys", () => {
  const hk = (accelerator: string, profileId: string | null = null): Hotkey => ({ id: "", name: "", enabled: true, profileId, trigger: { type: "shortcut", accelerator }, steps: [] });

  test("conflict kinds", async () => {
    make();
    const kinds = async (h: Hotkey) => (await mock.invoke("check_hotkey_conflicts", { hotkey: h })).map((c) => c.kind);
    expect(await kinds(hk("Numpad1"))).toEqual(expect.arrayContaining(["sounder", "bareKey"]));
    const val = await mock.invoke("check_hotkey_conflicts", { hotkey: hk("C", "pr_valorant") });
    expect(val.find((c) => c.kind === "gameBind")?.message).toBe("Bound to 'Ability 1' in VALORANT by default");
    expect(await kinds(hk("CommandOrControl+Shift+M"))).toEqual(expect.arrayContaining(["sounder", "system"]));
    expect(await kinds(hk("PrintScreen"))).toContain("unavailable");
    expect(await kinds(hk("CommandOrControl+Alt+F7"))).toEqual([]);
  });

  test("save validates and assigns ids", async () => {
    make();
    const clip = mock.state.clips[3]!;
    await expect(mock.invoke("save_hotkey", { hotkey: { ...hk("PrintScreen"), steps: [{ type: "playClip", clipId: clip.id }] } })).rejects.toContain("refused");
    await expect(mock.invoke("save_hotkey", { hotkey: hk("F8") })).rejects.toContain("action");
    const saved = await mock.invoke("save_hotkey", { hotkey: { ...hk("Mouse4"), steps: [{ type: "playClip", clipId: clip.id }] } });
    expect(saved.id).toMatch(/^hk_/);
    expect(saved.name).toBe(clip.name);
  });
});

describe("mock deck", () => {
  test("pairing returns a code, QR and expiry; auto-pair adds a device", async () => {
    make({ autoPairAfterMs: 5 });
    const info = await mock.invoke("begin_pairing", {});
    expect(info.code).toHaveLength(8);
    expect([...info.code].every((ch) => PAIR_ALPHABET.includes(ch))).toBe(true);
    expect(info.qrSvg.startsWith("<svg")).toBe(true);
    expect(info.expiresAt - Date.now()).toBeGreaterThan(4 * 60_000);
    expect(info.fingerprintShort).toMatch(/^[0-9A-F]{4} [0-9A-F]{4}$/);
    const before = (await mock.invoke("get_deck_info", {})).pairedDevices.length;
    await new Promise((r) => setTimeout(r, 20));
    expect((await mock.invoke("get_deck_info", {})).pairedDevices.length).toBe(before + 1);
    const dev = (await mock.invoke("get_deck_info", {})).pairedDevices[0]!;
    await mock.invoke("revoke_device", { deviceId: dev.id });
    expect((await mock.invoke("get_deck_info", {})).pairedDevices.some((d) => d.id === dev.id)).toBe(false);
  });
});

describe("mock explore", () => {
  test("inspect + import with progress; yt-dlp gating; Freesound needs a key", async () => {
    make();
    const mi = await mock.invoke("inspect_url", { url: "https://www.myinstants.com/en/instant/vine-boom-sound-70972/" });
    expect(mi.method).toBe("myinstants");
    expect(mi.blockedReason).toBeNull();
    const yt = await mock.invoke("inspect_url", { url: "https://www.youtube.com/watch?v=abc" });
    expect(yt.method).toBe("ytDlp");
    expect(yt.blockedReason).toContain("yt-dlp");
    await expect(mock.invoke("inspect_url", { url: "not a url" })).rejects.toContain("URL");

    const stages: string[] = [];
    await mock.listen("app://import-progress", (p) => stages.push(p.stage));
    const blocked = await mock.invoke("import_url", { url: "https://www.youtube.com/watch?v=abc", options: defaultImportOptions() });
    expect(blocked.error).toContain("yt-dlp");
    await mock.invoke("install_ytdlp", {});
    expect((await mock.invoke("get_tool_status", {})).ytdlp.found).toBe(true);
    const ok = await mock.invoke("import_url", { url: "https://www.myinstants.com/en/instant/vine-boom-sound-70972/", options: defaultImportOptions() });
    expect(ok.clip?.provenance?.sourceId).toBe("myinstants");
    await Promise.resolve();
    expect(stages).toEqual(expect.arrayContaining(["resolving", "downloading", "analyzing", "done", "failed"]));

    await expect(mock.invoke("freesound_search", { query: "boom", page: 1 })).rejects.toContain("API key");
    const st = await mock.invoke("get_app_state", {});
    await mock.invoke("update_settings", { settings: { ...st.settings, integrations: { ...st.settings.integrations, freesoundApiKey: "k" } } });
    const fs = await mock.invoke("freesound_search", { query: "boom", page: 1 });
    expect(fs.hits.length).toBeGreaterThan(0);
    const imported = await mock.invoke("import_freesound", { hit: fs.hits[0]!, options: defaultImportOptions() });
    expect(imported.clip?.provenance?.attribution).toBe(fs.hits[0]!.attribution);
    expect((await mock.invoke("get_explore_feed", { refresh: true })).trending.length).toBeGreaterThan(0);
  });
});

describe("mock settings & presets", () => {
  test("update_settings validates, emits state and persists when enabled", async () => {
    make({ persist: true });
    const states: number[] = [];
    await mock.listen("app://state", (s) => states.push(s.settings.audio.bufferMs));
    const st = await mock.invoke("get_app_state", {});
    await expect(mock.invoke("update_settings", { settings: { ...st.settings, audio: { ...st.settings.audio, bufferMs: 0 } } })).rejects.toContain("Buffer");
    await mock.invoke("update_settings", { settings: { ...st.settings, audio: { ...st.settings.audio, bufferMs: 20 } } });
    await Promise.resolve();
    expect(states).toEqual([20]);
    expect(JSON.parse(localStorage.getItem("sounder.mock.settings.v1")!).audio.bufferMs).toBe(20);
    mock.dispose();
    make({ persist: true });
    expect((await mock.invoke("get_app_state", {})).settings.audio.bufferMs).toBe(20);
  });

  test("save_preset copies built-ins, delete rejects built-ins, audition returns latency", async () => {
    make();
    const presets = await mock.invoke("list_presets", {});
    const robot = presets.find((p) => p.builtin)!;
    const copy = await mock.invoke("save_preset", { preset: robot });
    expect(copy.builtin).toBe(false);
    expect(copy.id).not.toBe(robot.id);
    await expect(mock.invoke("delete_preset", { presetId: robot.id })).rejects.toContain("Built-in");
    await mock.invoke("delete_preset", { presetId: copy.id });
    expect(await mock.invoke("audition_chain", { chain: robot.chain })).toBeGreaterThanOrEqual(0);
    await expect(mock.invoke("audition_chain", { chain: { ...robot.chain, wet: 3 } })).rejects.toContain("Wet");
  });

  test("deleting a preset clears it from profiles and reports a library change", async () => {
    make();
    const robot = (await mock.invoke("list_presets", {})).find((p) => p.builtin)!;
    const copy = await mock.invoke("save_preset", { preset: robot });
    const base = (await mock.invoke("list_profiles", {})).find((p) => p.id === "pr_default")!;
    const profile = await mock.invoke("save_profile", { profile: { ...base, id: "", name: "Uses copy", builtin: false, presetId: copy.id } });
    expect(profile.presetId).toBe(copy.id);
    const versions: number[] = [];
    await mock.listen("app://library-changed", (p) => versions.push(p.version));
    await mock.invoke("delete_preset", { presetId: copy.id });
    await Promise.resolve();
    expect(versions.length).toBe(1);
    expect((await mock.invoke("list_profiles", {})).find((p) => p.id === profile.id)?.presetId).toBeNull();
    // Saving the stale profile back (an editor opened before the delete) is rejected, like the core.
    await expect(mock.invoke("save_profile", { profile })).rejects.toContain("unknown preset");
  });
});
