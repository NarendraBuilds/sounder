import { describe, expect, test } from "bun:test";
import type { AudioDeviceInfo, Clip, FreesoundHit } from "../src/bindings";
import { viewForShortcut } from "../src/App";
import { createMockBackend } from "../src/lib/mock";
import { creditLine, creditsQuery } from "../src/views/explore/Credits";
import { normalizeUrl } from "../src/views/explore/ExploreView";
import { freesoundImportOptions } from "../src/views/explore/FreesoundPanel";
import { deviceOptions } from "../src/views/settings/AudioPanel";
import { parseExeNames } from "../src/views/settings/ProfilesPanel";
import { TEST_MOCK_OPTIONS } from "./helpers";

function device(name: string, extra: Partial<AudioDeviceInfo> = {}): AudioDeviceInfo {
  return { name, direction: "input", isDefault: false, isVirtual: false, channels: 1, defaultSampleRate: 48_000, ...extra };
}

function sampleClip(): Clip {
  const mock = createMockBackend(TEST_MOCK_OPTIONS);
  const clip = mock.state.clips[0];
  mock.dispose();
  if (!clip) throw new Error("no seeded clips");
  return structuredClone(clip);
}

describe("view shortcuts", () => {
  test("Ctrl/Cmd+1…6 map to views; other combos don't", () => {
    const k = (key: string, mods: Partial<Record<"ctrlKey" | "metaKey" | "altKey" | "shiftKey", boolean>> = {}) => ({ key, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...mods });
    expect(viewForShortcut(k("1", { ctrlKey: true }))).toBe("library");
    expect(viewForShortcut(k("6", { metaKey: true }))).toBe("settings");
    expect(viewForShortcut(k("7", { ctrlKey: true }))).toBeNull();
    expect(viewForShortcut(k("0", { ctrlKey: true }))).toBeNull();
    expect(viewForShortcut(k("1"))).toBeNull();
    expect(viewForShortcut(k("1", { ctrlKey: true, shiftKey: true }))).toBeNull();
    expect(viewForShortcut(k("1", { ctrlKey: true, altKey: true }))).toBeNull();
    expect(viewForShortcut(k("a", { ctrlKey: true }))).toBeNull();
  });
});

describe("settings helpers", () => {
  test("deviceOptions lists devices after the default and keeps a missing saved device", () => {
    const devices = [device("USB Mic", { isDefault: true }), device("CABLE Output", { isVirtual: true })];
    expect(deviceOptions(devices, null, "System default")).toEqual([
      { value: "", label: "System default" },
      { value: "USB Mic", label: "USB Mic (default)" },
      { value: "CABLE Output", label: "CABLE Output — virtual" },
    ]);
    const withMissing = deviceOptions(devices, "Old Headset", "System default");
    expect(withMissing.at(-1)).toEqual({ value: "Old Headset", label: "Old Headset (not connected)" });
    expect(deviceOptions(devices, "USB Mic", "x").length).toBe(3);
  });

  test("parseExeNames splits on commas, semicolons and newlines, trims and dedupes", () => {
    expect(parseExeNames(" a.exe, b.exe\nc.exe;a.exe ,, ")).toEqual(["a.exe", "b.exe", "c.exe"]);
    expect(parseExeNames("   ")).toEqual([]);
  });
});

describe("explore helpers", () => {
  test("normalizeUrl adds https to bare hosts and rejects non-web links", () => {
    expect(normalizeUrl("  youtube.com/watch?v=abc ")).toBe("https://youtube.com/watch?v=abc");
    expect(normalizeUrl("http://example.org/a.mp3")).toBe("http://example.org/a.mp3");
    for (const bad of ["", "   ", "localhost", "ftp://example.com/x", "javascript:alert(1)", "file:///C:/x.mp3", "not a url"]) expect(normalizeUrl(bad)).toBeNull();
  });

  test("freesoundImportOptions carries license and attribution with the clip", () => {
    const hit: FreesoundHit = {
      id: 42,
      name: "Door creak",
      username: "foley_fan",
      durationS: 2.5,
      license: "ccBy",
      licenseUrl: "https://creativecommons.org/licenses/by/4.0/",
      previewUrl: "https://cdn.freesound.org/previews/42.mp3",
      pageUrl: "https://freesound.org/s/42/",
      tags: ["door"],
      attribution: "Door creak by foley_fan (CC BY 4.0)",
    };
    const opts = freesoundImportOptions(hit, false);
    expect(opts).toMatchObject({
      name: "Door creak",
      sourceId: "freesound",
      sourceUrl: hit.pageUrl,
      license: "ccBy",
      attribution: hit.attribution,
      trimSilence: false,
      tags: { category: ["sfx"] },
    });
    expect(freesoundImportOptions(hit, true).trimSilence).toBe(true);
  });

  test("creditsQuery asks for every attribution-licensed clip, hidden ones included", () => {
    const q = creditsQuery();
    expect(q.facets).toEqual({ license: ["ccBy", "ccByNc"] });
    expect(q.visibility).toEqual({ showExplicit: true, showEarRape: true, hideMisleading: false });
    expect(q.sort).toBe("name");
    expect(q.limit).toBeNull();
  });

  test("creditLine prefers the stored attribution, else name + license + source", () => {
    const clip = sampleClip();
    const withAttribution: Clip = { ...clip, provenance: { sourceId: "freesound", sourceUrl: "https://freesound.org/s/1/", license: "ccBy", attribution: "  Boom by someone  ", importedAt: 0 } };
    expect(creditLine(withAttribution)).toBe("Boom by someone");
    const noAttribution: Clip = { ...withAttribution, name: "Boom", provenance: { ...withAttribution.provenance!, attribution: null } };
    expect(creditLine(noAttribution)).toBe("“Boom” — CC BY (attribution required) (https://freesound.org/s/1/)");
    expect(creditLine({ ...clip, name: "Local", provenance: null })).toBe("“Local” — license unknown");
  });
});
