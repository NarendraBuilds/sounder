/** Mock handlers: library queries, clip edits, favorites, imports/packs, collections, transcription. */
import type { Clip, Collection, Facet, ImportOptions, ImportResult, Provenance } from "../../bindings";
import { defaultClipSettings } from "../defaults";
import { isDerivedFacet } from "../facets";
import { titleCase } from "../format";
import { applyClipPatch, effectiveDurationMs } from "../patch";
import { autoTags } from "./explore";
import { dropQueued, stopVoice } from "./handlers-playback";
import { mockWaveform } from "./media";
import { runQuery } from "./query";
import { hashString, prng } from "./seed";
import type { MockState } from "./state";
import type { HandlerGroup } from "./types";

/** Largest page `query_clips` returns for an explicit limit (the core's `MAX_QUERY_LIMIT`). */
export const MAX_QUERY_LIMIT = 500;

const SUPPORTED_EXT = new Set(["wav", "mp3", "ogg", "flac", "m4a", "aac", "webm"]);
const COLORS = ["#5b6cff", "#8b5cf6", "#ec4899", "#f59e0b", "#22c55e", "#06b6d4", "#ef4444", "#14b8a6"];

/** Parameters for a newly imported clip. */
export interface NewClip {
  name: string;
  durationMs: number;
  tags: Partial<Record<Facet, string[]>>;
  provenance: Provenance;
  emoji?: string | null;
  color?: string | null;
  transcript?: string | null;
  /** Fair-play flag (sounds like a real game callout). */
  misleading?: boolean;
}

function mergeTags(...sets: Partial<Record<Facet, string[]>>[]): Partial<Record<Facet, string[]>> {
  const out: Partial<Record<Facet, string[]>> = {};
  for (const set of sets) {
    for (const [f, vals] of Object.entries(set) as [Facet, string[] | undefined][]) {
      if (!vals || vals.length === 0 || isDerivedFacet(f)) continue;
      out[f] = [...new Set([...(out[f] ?? []), ...vals])];
    }
  }
  return out;
}

/** Add a clip to the library (no version bump; callers bump once per batch). */
export function addClip(s: MockState, n: NewClip): Clip {
  const id = s.newId("c");
  const rand = prng(hashString(id));
  const lufs = Math.round((-22 + rand() * 12) * 10) / 10;
  const clip: Clip = {
    id,
    name: n.name,
    fileName: `${id}.ogg`,
    sourceDurationMs: n.durationMs + 180,
    durationMs: n.durationMs,
    sourceSampleRate: 48000,
    sourceChannels: 2,
    lufs,
    peakDbtp: Math.min(0, Math.round((lufs + 14) * 10) / 10),
    normGainDb: Math.round((s.settings.library.targetLufs - lufs) * 10) / 10,
    createdAt: s.now(),
    playCount: 0,
    lastPlayedAt: null,
    isFavorite: false,
    favoriteOrder: null,
    contentRating: "clean",
    loudnessProfile: lufs > -10 ? "loud" : "normal",
    misleading: n.misleading ?? false,
    transcript: n.transcript ?? null,
    tags: n.tags,
    provenance: n.provenance,
    settings: {
      ...defaultClipSettings(),
      emoji: n.emoji || "🔊",
      color: n.color || COLORS[Math.floor(rand() * COLORS.length)]!,
    },
  };
  s.clips.push(clip);
  return clip;
}

/** Shared import tail: tags (initial + auto), provenance from options, warnings. */
export function importWithOptions(s: MockState, input: string, title: string, durationMs: number, options: ImportOptions, extraTags: Partial<Record<Facet, string[]>> = {}): ImportResult {
  const warnings: string[] = [];
  const auto = options.autoTag ? autoTags(title) : {};
  const rand = prng(hashString(input));
  if (options.trimSilence) warnings.push(`Trimmed ${Math.round(40 + rand() * 400)} ms of silence`);
  if (rand() > 0.75) warnings.push("Clipped peaks detected; the limiter will catch them");
  const clip = addClip(s, {
    name: options.name?.trim() || title,
    durationMs,
    tags: mergeTags(extraTags, auto, options.tags),
    provenance: {
      sourceId: options.sourceId || "local",
      sourceUrl: options.sourceUrl,
      license: options.license,
      attribution: options.attribution,
      importedAt: s.now(),
    },
    emoji: options.emoji,
    color: options.color,
  });
  return { input, clip: structuredClone(clip), error: null, warnings };
}

function fileTitle(path: string): string {
  const file = path.split(/[\\/]/).pop() ?? path;
  const base = file.replace(/\.[^.]+$/, "");
  return titleCase(base.replace(/[_]+/g, " ").replace(/\s*\(\d+\)$/, "")) || "Untitled";
}

type LibraryCommands =
  | "get_taxonomy"
  | "query_clips"
  | "get_clip"
  | "update_clip"
  | "delete_clips"
  | "toggle_favorite"
  | "reorder_favorites"
  | "import_files"
  | "get_waveform"
  | "export_pack"
  | "import_pack"
  | "list_collections"
  | "save_collection"
  | "delete_collection"
  | "add_to_collection"
  | "remove_from_collection"
  | "transcribe_clip";

function findCollection(s: MockState, id: string): Collection {
  const c = s.collections.find((x) => x.id === id);
  if (!c) throw new Error(`Collection not found: ${id}`);
  return c;
}

/** Whether both whisper.cpp paths are configured (transcription available). */
export function whisperAvailable(s: MockState): boolean {
  const i = s.settings.integrations;
  return Boolean(i.whisperCliPath?.trim() && i.whisperModelPath?.trim());
}

/** Library handlers: query, clip CRUD, tags, collections, imports, waveforms and transcription. */
export function libraryHandlers(s: MockState): HandlerGroup<LibraryCommands> {
  return {
    get_taxonomy: () => s.taxonomy(),

    query_clips: ({ query }) => {
      // Like the core (`MAX_QUERY_LIMIT`): explicit limits are clamped, `null` is unpaged.
      const limit = query.limit == null ? null : Math.min(query.limit, MAX_QUERY_LIMIT);
      const page = runQuery({ ...query, limit }, {
        clips: s.clips,
        collections: s.collections,
        taxonomy: s.taxonomy(),
        status: s.statusContext(),
        visibility: s.visibility(),
      });
      return structuredClone(page);
    },

    get_clip: ({ clipId }) => structuredClone(s.findClip(clipId)),

    update_clip: async ({ clipId, patch }) => {
      const clip = s.findClip(clipId);
      if (patch.settings) {
        const st = patch.settings;
        if (st.volumeDb < -24 || st.volumeDb > 6) throw new Error("Volume must be between -24 and +6 dB");
        if (st.speed < 0.5 || st.speed > 2) throw new Error("Speed must be between 0.5× and 2×");
        if (st.pitchSt < -12 || st.pitchSt > 12) throw new Error("Pitch must be between -12 and +12 semitones");
        if (st.startMs < 0 || (st.endMs !== null && st.endMs <= st.startMs)) throw new Error("Trim end must be after trim start");
      }
      await s.sleep(40);
      const next = applyClipPatch(clip, patch);
      next.durationMs = effectiveDurationMs(next.sourceDurationMs, next.settings);
      s.replaceClip(next);
      s.bumpLibrary();
      return structuredClone(next);
    },

    delete_clips: async ({ clipIds }) => {
      const ids = new Set(clipIds);
      await s.sleep(60);
      s.clips = s.clips.filter((c) => !ids.has(c.id));
      s.collections = s.collections.map((c) =>
        c.kind.type === "manual" ? { ...c, kind: { type: "manual", clipIds: c.kind.clipIds.filter((id) => !ids.has(id)) } } : c,
      );
      s.hotkeys = s.hotkeys
        .map((h) => ({ ...h, steps: h.steps.filter((st) => !((st.type === "playClip" || st.type === "stopClip") && ids.has(st.clipId))) }))
        .filter((h) => h.steps.length > 0);
      for (const v of [...s.voices.values()]) if (ids.has(v.clipId)) stopVoice(s, v);
      dropQueued(s, (q) => ids.has(q.clipId));
      s.bumpLibrary();
      return null;
    },

    toggle_favorite: ({ clipId }) => {
      const clip = s.findClip(clipId);
      const maxOrder = Math.max(-1, ...s.clips.filter((c) => c.isFavorite).map((c) => c.favoriteOrder ?? 0));
      const next: Clip = clip.isFavorite ? { ...clip, isFavorite: false, favoriteOrder: null } : { ...clip, isFavorite: true, favoriteOrder: maxOrder + 1 };
      s.replaceClip(next);
      s.bumpLibrary();
      return structuredClone(next);
    },

    reorder_favorites: ({ clipIds }) => {
      const listed = clipIds.filter((id) => s.clips.some((c) => c.id === id && c.isFavorite));
      const rest = s.clips
        .filter((c) => c.isFavorite && !listed.includes(c.id))
        .sort((a, b) => (a.favoriteOrder ?? 0) - (b.favoriteOrder ?? 0))
        .map((c) => c.id);
      const order = new Map([...listed, ...rest].map((id, i) => [id, i]));
      s.clips = s.clips.map((c) => (order.has(c.id) ? { ...c, favoriteOrder: order.get(c.id)! } : c));
      s.bumpLibrary();
      return null;
    },

    import_files: async ({ paths, options }) => {
      const results: ImportResult[] = [];
      for (const path of paths) {
        await s.sleep(180);
        const ext = (path.split(".").pop() ?? "").toLowerCase();
        if (ext === "opus") {
          results.push({ input: path, clip: null, error: "Opus files can't be decoded yet. Convert to OGG Vorbis, MP3 or WAV.", warnings: [] });
          continue;
        }
        if (!SUPPORTED_EXT.has(ext)) {
          results.push({ input: path, clip: null, error: `Unsupported file type ".${ext}". Use WAV, MP3, OGG, FLAC or M4A.`, warnings: [] });
          continue;
        }
        const rand = prng(hashString(path));
        results.push(importWithOptions(s, path, fileTitle(path), Math.round(400 + rand() * 7000), { ...options, sourceId: options.sourceId || "local" }));
      }
      if (results.some((r) => r.clip)) s.bumpLibrary();
      return results;
    },

    get_waveform: ({ clipId, buckets }) => {
      s.findClip(clipId);
      return mockWaveform(clipId, buckets);
    },

    export_pack: async ({ clipIds, path }) => {
      if (!path.trim()) throw new Error("Choose where to save the pack");
      if (clipIds.length === 0) throw new Error("Select at least one clip to export");
      clipIds.forEach((id) => s.findClip(id));
      await s.sleep(500);
      s.toast("success", `Exported ${clipIds.length} clip${clipIds.length === 1 ? "" : "s"} to ${path.split(/[\\/]/).pop()}`);
      return null;
    },

    import_pack: async ({ path }) => {
      if (!/\.sounderpack$/i.test(path)) return [{ input: path, clip: null, error: "Not a .sounderpack file", warnings: [] }];
      await s.sleep(600);
      const names = ["Pack: Bonk", "Pack: Tactical Nuke", "Pack: Sus"];
      const results = names.map((name, i) =>
        importWithOptions(s, `${path}#${i}`, name, 900 + i * 700, {
          name,
          tags: { category: ["memes"], memeType: ["reaction"] },
          trimSilence: false,
          silenceThresholdDb: -50,
          normalize: true,
          sourceId: "pack",
          sourceUrl: null,
          license: "unknown",
          attribution: null,
          autoTag: false,
          emoji: ["🔨", "☢️", "📮"][i]!,
          color: null,
        }),
      );
      s.bumpLibrary();
      return results;
    },

    list_collections: () => structuredClone([...s.collections].sort((a, b) => a.sort - b.sort)),

    save_collection: ({ collection }) => {
      const name = collection.name.trim();
      if (!name) throw new Error("Give the collection a name");
      const existing = s.collections.find((c) => c.id === collection.id);
      const saved: Collection = {
        ...structuredClone(collection),
        name,
        id: existing ? collection.id : s.newId("col"),
        sort: existing ? collection.sort : Math.max(-1, ...s.collections.map((c) => c.sort)) + 1,
      };
      if (existing) s.collections = s.collections.map((c) => (c.id === saved.id ? saved : c));
      else s.collections.push(saved);
      s.bumpLibrary();
      return structuredClone(saved);
    },

    delete_collection: ({ collectionId }) => {
      findCollection(s, collectionId);
      s.collections = s.collections.filter((c) => c.id !== collectionId);
      s.hotkeys = s.hotkeys.map((h) => ({ ...h, steps: h.steps.filter((st) => !(st.type === "playRandom" && st.collectionId === collectionId)) }));
      s.bumpLibrary();
      return null;
    },

    add_to_collection: ({ collectionId, clipIds }) => {
      const col = findCollection(s, collectionId);
      if (col.kind.type !== "manual") throw new Error("Smart collections update automatically; clips can't be added by hand");
      clipIds.forEach((id) => s.findClip(id));
      const next: Collection = { ...col, kind: { type: "manual", clipIds: [...new Set([...col.kind.clipIds, ...clipIds])] } };
      s.collections = s.collections.map((c) => (c.id === col.id ? next : c));
      s.bumpLibrary();
      return structuredClone(next);
    },

    remove_from_collection: ({ collectionId, clipIds }) => {
      const col = findCollection(s, collectionId);
      if (col.kind.type !== "manual") throw new Error("Smart collections update automatically; edit the filter instead");
      const drop = new Set(clipIds);
      const next: Collection = { ...col, kind: { type: "manual", clipIds: col.kind.clipIds.filter((id) => !drop.has(id)) } };
      s.collections = s.collections.map((c) => (c.id === col.id ? next : c));
      s.bumpLibrary();
      return structuredClone(next);
    },

    transcribe_clip: async ({ clipId }) => {
      const clip = s.findClip(clipId);
      if (!whisperAvailable(s)) throw new Error("whisper.cpp isn't set up. Set the CLI and model paths in Settings → Integrations.");
      await s.sleep(1500);
      const next: Clip = { ...clip, transcript: clip.transcript ?? clip.name.replace(/[–—-].*$/, "").trim().toLowerCase() };
      s.replaceClip(next);
      s.bumpLibrary();
      return structuredClone(next);
    },
  };
}
