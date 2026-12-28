/**
 * Pure implementation of `query_clips` semantics for the mock backend:
 * visibility -> collection -> fuzzy text -> facets (AND across facets, OR within one) -> sort -> page.
 * Facet counts for facet F are computed with every filter applied *except* F's own selection, so
 * chips keep showing how many clips selecting another value of F would add.
 */
import type { Clip, ClipPage, ClipQuery, Collection, Facet, FacetDef, SortOrder, Visibility } from "../../bindings";
import { ALL_FACETS, clipFacets, type StatusContext } from "../facets";

/** Everything a query needs besides the query itself. */
export interface QueryContext {
  clips: readonly Clip[];
  collections: readonly Collection[];
  taxonomy: readonly FacetDef[];
  status: StatusContext;
  /** Effective visibility (settings + active profile) used when `query.visibility` is null. */
  visibility: Visibility;
}

type FacetMap = Partial<Record<Facet, string[]>>;

/** Is the clip hidden by the visibility rules? */
export function hiddenByVisibility(clip: Clip, vis: Visibility): boolean {
  if (!vis.showExplicit && clip.contentRating === "explicit") return true;
  if (!vis.showEarRape && clip.loudnessProfile === "earRape") return true;
  if (vis.hideMisleading && clip.misleading) return true;
  return false;
}

/** Ordered subsequence match ("vnbm" matches "vine boom"). */
function isSubsequence(needle: string, hay: string): boolean {
  let i = 0;
  for (let j = 0; j < hay.length && i < needle.length; j++) if (hay[j] === needle[i]) i++;
  return i === needle.length;
}

function normalize(s: string): string {
  return s
    .toLowerCase()
    .normalize("NFKD")
    .replace(/[̀-ͯ]/g, "")
    .replace(/[’']/g, "");
}

/** Searchable text fields of a clip with weights. */
function haystacks(clip: Clip, facets: FacetMap, taxonomy: readonly FacetDef[]): { text: string; weight: number; name: boolean }[] {
  const tagWords: string[] = [];
  for (const [facet, values] of Object.entries(facets) as [Facet, string[]][]) {
    if (facet === "status" || facet === "length") continue;
    const def = taxonomy.find((d) => d.facet === facet);
    for (const v of values) {
      tagWords.push(v);
      const label = def?.values.find((x) => x.id === v)?.label;
      if (label) tagWords.push(label);
    }
  }
  const source = [clip.provenance?.sourceId ?? "", clip.provenance?.attribution ?? ""].join(" ");
  return [
    { text: normalize(clip.name), weight: 3, name: true },
    { text: normalize(tagWords.join(" ")), weight: 2, name: false },
    { text: normalize(clip.transcript ?? ""), weight: 1.5, name: false },
    { text: normalize(source), weight: 1, name: false },
  ];
}

/**
 * Fuzzy text score (higher = better) or `null` when some token doesn't match. Every whitespace
 * token must match a field as a substring, or the name as an ordered subsequence (typo-tolerant).
 */
export function textScore(clip: Clip, facets: FacetMap, taxonomy: readonly FacetDef[], text: string): number | null {
  const tokens = normalize(text).split(/\s+/).filter(Boolean);
  if (tokens.length === 0) return 0;
  const fields = haystacks(clip, facets, taxonomy);
  let score = 0;
  for (const tok of tokens) {
    let best = 0;
    for (const f of fields) {
      if (!f.text) continue;
      const idx = f.text.indexOf(tok);
      if (idx >= 0) {
        const wordStart = idx === 0 || /[^a-z0-9]/.test(f.text[idx - 1]!);
        let s = f.weight * (wordStart ? 2 : 1.2);
        if (f.name && idx === 0) s += 2;
        if (f.name && f.text === tok) s += 3;
        best = Math.max(best, s);
      } else if (f.name && tok.length >= 3 && isSubsequence(tok, f.text.replace(/[^a-z0-9]/g, ""))) {
        best = Math.max(best, f.weight * 0.5);
      }
    }
    if (best === 0) return null;
    score += best;
  }
  return score;
}

function matchesFacets(facets: FacetMap, selection: FacetMap, except?: Facet): boolean {
  for (const [facet, wanted] of Object.entries(selection) as [Facet, string[] | undefined][]) {
    if (facet === except || !wanted || wanted.length === 0) continue;
    const have = facets[facet];
    if (!have || !have.some((v) => wanted.includes(v))) return false;
  }
  return true;
}

function compareName(a: Clip, b: Clip): number {
  return a.name.localeCompare(b.name, undefined, { sensitivity: "base", numeric: true });
}

function sortClips(list: { clip: Clip; score: number }[], sort: SortOrder, hasText: boolean, manualOrder: Map<string, number> | null): void {
  const cmp: Record<SortOrder, (a: { clip: Clip; score: number }, b: { clip: Clip; score: number }) => number> = {
    relevance: (a, b) => {
      if (hasText && b.score !== a.score) return b.score - a.score;
      if (manualOrder) return (manualOrder.get(a.clip.id) ?? 0) - (manualOrder.get(b.clip.id) ?? 0);
      return compareName(a.clip, b.clip);
    },
    name: (a, b) => compareName(a.clip, b.clip),
    recentlyAdded: (a, b) => b.clip.createdAt - a.clip.createdAt || compareName(a.clip, b.clip),
    recentlyPlayed: (a, b) => {
      const x = a.clip.lastPlayedAt;
      const y = b.clip.lastPlayedAt;
      if (x === y) return compareName(a.clip, b.clip);
      if (x === null) return 1;
      if (y === null) return -1;
      return y - x;
    },
    mostPlayed: (a, b) => b.clip.playCount - a.clip.playCount || compareName(a.clip, b.clip),
    duration: (a, b) => a.clip.durationMs - b.clip.durationMs || compareName(a.clip, b.clip),
    favoriteOrder: (a, b) => {
      const x = a.clip.isFavorite ? (a.clip.favoriteOrder ?? Number.MAX_SAFE_INTEGER) : null;
      const y = b.clip.isFavorite ? (b.clip.favoriteOrder ?? Number.MAX_SAFE_INTEGER) : null;
      if (x !== null && y !== null) return x - y || compareName(a.clip, b.clip);
      if (x !== null) return -1;
      if (y !== null) return 1;
      return compareName(a.clip, b.clip);
    },
  };
  list.sort(cmp[sort] ?? cmp.relevance);
}

/** Members of a collection (manual: listed ids in order; smart: evaluated query). */
function collectionMembers(col: Collection, ctx: QueryContext, depth: number): { ids: Set<string>; order: Map<string, number> | null } {
  if (col.kind.type === "manual") {
    return { ids: new Set(col.kind.clipIds), order: new Map(col.kind.clipIds.map((id, i) => [id, i])) };
  }
  if (depth > 3) return { ids: new Set(), order: null };
  const inner = runQueryInternal({ ...col.kind.query, limit: null, offset: null }, ctx, depth + 1);
  return { ids: new Set(inner.clips.map((c) => c.id)), order: null };
}

function runQueryInternal(query: ClipQuery, ctx: QueryContext, depth: number): ClipPage {
  const vis = query.visibility ?? ctx.visibility;
  let base = ctx.clips.filter((c) => !hiddenByVisibility(c, vis));

  let manualOrder: Map<string, number> | null = null;
  let smartSort: SortOrder | null = null;
  if (query.collectionId) {
    const col = ctx.collections.find((c) => c.id === query.collectionId);
    if (!col) return { clips: [], total: 0, facetCounts: {} };
    const members = collectionMembers(col, ctx, depth);
    base = base.filter((c) => members.ids.has(c.id));
    manualOrder = members.order;
    if (col.kind.type === "smart") smartSort = col.kind.query.sort;
  }

  const text = query.text?.trim() ?? "";
  const facetCache = new Map<string, FacetMap>();
  const facetsOf = (c: Clip): FacetMap => {
    let f = facetCache.get(c.id);
    if (!f) {
      f = clipFacets(c, ctx.status);
      facetCache.set(c.id, f);
    }
    return f;
  };

  const scored: { clip: Clip; score: number }[] = [];
  for (const clip of base) {
    const score = text ? textScore(clip, facetsOf(clip), ctx.taxonomy, text) : 0;
    if (score !== null) scored.push({ clip, score });
  }

  const selection = query.facets ?? {};
  const results = scored.filter((s) => matchesFacets(facetsOf(s.clip), selection));

  const facetCounts: Partial<Record<Facet, Record<string, number>>> = {};
  for (const facet of ALL_FACETS) {
    const counts: Record<string, number> = {};
    for (const s of scored) {
      const fm = facetsOf(s.clip);
      if (!matchesFacets(fm, selection, facet)) continue;
      for (const v of fm[facet] ?? []) counts[v] = (counts[v] ?? 0) + 1;
    }
    facetCounts[facet] = counts;
  }

  const sort = query.sort === "relevance" && !text && smartSort ? smartSort : query.sort;
  sortClips(results, sort, text.length > 0, manualOrder);

  const offset = Math.max(0, query.offset ?? 0);
  const end = query.limit == null ? undefined : offset + Math.max(0, query.limit);
  return { clips: results.slice(offset, end).map((r) => r.clip), total: results.length, facetCounts };
}

/** Run a library query. */
export function runQuery(query: ClipQuery, ctx: QueryContext): ClipPage {
  return runQueryInternal(query, ctx, 0);
}
