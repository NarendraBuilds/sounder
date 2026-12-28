/** Library browsing state: taxonomy, the current query, results, selection and the open editor. */
import { create } from "zustand";
import type { ClipPage, ClipQuery, Facet, FacetDef, SortOrder } from "../bindings";
import { api } from "../lib/api";
import { compactFacets, emptyQuery, facetVisibleFor } from "../lib/facets";
import { run } from "./run";

/** Selection gesture. */
export type SelectMode = "single" | "toggle" | "range";

interface LibraryStore {
  taxonomy: FacetDef[];
  query: ClipQuery;
  page: ClipPage | null;
  loading: boolean;
  selected: string[];
  anchor: string | null;
  editingId: string | null;
  loadTaxonomy(): Promise<void>;
  refresh(): Promise<void>;
  setText(text: string): void;
  toggleFacet(facet: Facet, value: string): void;
  setFacet(facet: Facet, values: string[]): void;
  clearFacets(): void;
  setSort(sort: SortOrder): void;
  setCollection(collectionId: string | null): void;
  /** Replace the whole query (e.g. "show agent X" from Explore). */
  setQuery(query: Partial<ClipQuery>): void;
  select(clipId: string, mode: SelectMode): void;
  selectAll(): void;
  clearSelection(): void;
  openEditor(clipId: string | null): void;
}

/** Initial library store state. */
export const initialLibrary = {
  taxonomy: [] as FacetDef[],
  query: emptyQuery(),
  page: null as ClipPage | null,
  loading: false,
  selected: [] as string[],
  anchor: null as string | null,
  editingId: null as string | null,
};

/** Drop selections of facets that no longer apply to the selected categories (e.g. meme type after leaving Memes). */
export function pruneFacets(facets: ClipQuery["facets"], taxonomy: readonly FacetDef[]): ClipQuery["facets"] {
  const out = compactFacets(facets);
  const cats = out.category ?? [];
  for (const def of taxonomy) {
    if (out[def.facet] && !facetVisibleFor(def, cats)) delete out[def.facet];
  }
  return out;
}

let querySeq = 0;

/** Library browsing state: query, results, selection and the open editor. */
export const useLibrary = create<LibraryStore>()((set, get) => {
  const update = (q: Partial<ClipQuery>) => {
    set((s) => ({ query: { ...s.query, ...q, offset: null } }));
    void get().refresh();
  };
  return {
    ...initialLibrary,
    query: emptyQuery(),
    async loadTaxonomy() {
      const taxonomy = await run(api.getTaxonomy());
      if (taxonomy) set({ taxonomy });
    },
    async refresh() {
      const seq = ++querySeq;
      set({ loading: true });
      const page = await run(api.queryClips(get().query), { errorPrefix: "Search failed" });
      if (seq !== querySeq) return;
      if (!page) {
        set({ loading: false });
        return;
      }
      const ids = new Set(page.clips.map((c) => c.id));
      set((s) => ({
        page,
        loading: false,
        selected: s.selected.filter((id) => ids.has(id)),
        editingId: s.editingId,
      }));
    },
    setText(text) {
      const t = text.trim() ? text : null;
      if (t === get().query.text) return;
      update({ text: t });
    },
    toggleFacet(facet, value) {
      const cur = get().query.facets[facet] ?? [];
      const next = cur.includes(value) ? cur.filter((v) => v !== value) : [...cur, value];
      update({ facets: pruneFacets({ ...get().query.facets, [facet]: next }, get().taxonomy) });
    },
    setFacet(facet, values) {
      update({ facets: pruneFacets({ ...get().query.facets, [facet]: values }, get().taxonomy) });
    },
    clearFacets() {
      update({ facets: {} });
    },
    setSort(sort) {
      update({ sort });
    },
    setCollection(collectionId) {
      update({ collectionId });
    },
    setQuery(q) {
      update({ ...emptyQuery(), ...q, facets: pruneFacets(q.facets ?? {}, get().taxonomy) });
    },
    select(clipId, mode) {
      const { selected, anchor, page } = get();
      if (mode === "single") {
        set({ selected: [clipId], anchor: clipId });
        return;
      }
      if (mode === "toggle") {
        set({ selected: selected.includes(clipId) ? selected.filter((id) => id !== clipId) : [...selected, clipId], anchor: clipId });
        return;
      }
      const ids = page?.clips.map((c) => c.id) ?? [];
      const a = anchor ? ids.indexOf(anchor) : -1;
      const b = ids.indexOf(clipId);
      if (a < 0 || b < 0) {
        set({ selected: [clipId], anchor: clipId });
        return;
      }
      const [lo, hi] = a < b ? [a, b] : [b, a];
      set({ selected: [...new Set([...selected, ...ids.slice(lo, hi + 1)])] });
    },
    selectAll() {
      set({ selected: get().page?.clips.map((c) => c.id) ?? [] });
    },
    clearSelection() {
      set({ selected: [], anchor: null });
    },
    openEditor(clipId) {
      set({ editingId: clipId });
    },
  };
});
