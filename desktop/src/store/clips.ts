/** Small cache of clip display info (name/emoji/color) for clips outside the current library page. */
import { create } from "zustand";
import type { Clip } from "../bindings";
import { api } from "../lib/api";
import { useLibrary } from "./library";

/** What the now-playing bar and macro summaries need about a clip. */
export interface ClipLabel {
  name: string;
  emoji: string;
  color: string;
}

interface ClipCacheStore {
  byId: Record<string, ClipLabel>;
  /** Fetch labels for ids not on the current page or already cached. */
  ensure(ids: readonly string[]): void;
  remember(clips: readonly Clip[]): void;
}

const inflight = new Set<string>();

function label(c: Clip): ClipLabel {
  return { name: c.name, emoji: c.settings.emoji, color: c.settings.color };
}

/** Display info (name/emoji/color) for clips outside the current library page. */
export const useClipCache = create<ClipCacheStore>()((set, get) => ({
  byId: {},
  ensure(ids) {
    const page = useLibrary.getState().page?.clips ?? [];
    for (const id of ids) {
      if (!id || get().byId[id] || inflight.has(id)) continue;
      const onPage = page.find((c) => c.id === id);
      if (onPage) {
        get().remember([onPage]);
        continue;
      }
      inflight.add(id);
      api
        .getClip(id)
        .then((c) => get().remember([c]))
        .catch(() => set((s) => ({ byId: { ...s.byId, [id]: { name: "Deleted clip", emoji: "❔", color: "#64748b" } } })))
        .finally(() => inflight.delete(id));
    }
  },
  remember(clips) {
    if (clips.length === 0) return;
    set((s) => {
      const byId = { ...s.byId };
      for (const c of clips) byId[c.id] = label(c);
      return { byId };
    });
  },
}));

/** Label of a clip: from the current page, the cache, or `null` while loading. */
export function useClipLabel(clipId: string): ClipLabel | null {
  const fromPage = useLibrary((s) => s.page?.clips.find((c) => c.id === clipId));
  const cached = useClipCache((s) => s.byId[clipId]);
  return fromPage ? label(fromPage) : (cached ?? null);
}
