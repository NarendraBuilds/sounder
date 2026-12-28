/** Turn a facet definition + result counts into the chips a filter UI shows. */
import type { ClipPage, Facet, FacetDef } from "../../bindings";

/** One selectable filter value. */
export interface FacetOption {
  id: string;
  label: string;
  emoji: string | null;
  description: string | null;
  count: number;
  selected: boolean;
}

/** Facets rendered above the grid (category tabs, meme-type row, Valorant picker) instead of the sidebar. */
export const TOP_FACETS: ReadonlySet<Facet> = new Set<Facet>(["category", "memeType", "agent", "role", "lineType"]);

/**
 * Options of `def` in taxonomy order, plus values only present in the counts (custom tags).
 * Hidden-by-default values appear only when selected or when the core counted matching clips
 * (it already applies the visibility settings).
 */
export function facetOptions(def: FacetDef, page: ClipPage | null, selected: readonly string[] = []): FacetOption[] {
  const counts = page?.facetCounts[def.facet] ?? {};
  const sel = new Set(selected);
  const out: FacetOption[] = [];
  const known = new Set<string>();
  for (const v of def.values) {
    known.add(v.id);
    const count = counts[v.id] ?? 0;
    if (v.hiddenByDefault && count === 0 && !sel.has(v.id)) continue;
    out.push({ id: v.id, label: v.label, emoji: v.emoji, description: v.description, count, selected: sel.has(v.id) });
  }
  for (const [id, count] of Object.entries(counts)) {
    if (known.has(id) || count === undefined) continue;
    known.add(id);
    out.push({ id, label: id, emoji: null, description: null, count, selected: sel.has(id) });
  }
  for (const id of sel) {
    if (!known.has(id)) out.push({ id, label: id, emoji: null, description: null, count: 0, selected: true });
  }
  return out;
}
