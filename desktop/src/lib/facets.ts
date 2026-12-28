/**
 * Facet helpers mirroring `sounder_model::taxonomy` (stored vs derived facets, length buckets,
 * derived values for a clip) plus label lookups over a `FacetDef[]` taxonomy.
 */
import type { Clip, ClipQuery, ContentRating, Facet, FacetDef, FacetValue, License, LoudnessProfile } from "../bindings";

/** Every facet in display order (same as `Facet::ALL`). */
export const ALL_FACETS: Facet[] = [
  "category",
  "memeType",
  "mood",
  "agent",
  "role",
  "lineType",
  "language",
  "era",
  "custom",
  "length",
  "loudness",
  "source",
  "license",
  "contentRating",
  "status",
];

const DERIVED = new Set<Facet>(["length", "loudness", "source", "license", "contentRating", "status"]);

/** Derived facets are computed from clip fields and never stored in `Clip.tags`. */
export function isDerivedFacet(facet: Facet): boolean {
  return DERIVED.has(facet);
}

/** Facets a user can tag a clip with. */
export const STORED_FACETS: Facet[] = ALL_FACETS.filter((f) => !DERIVED.has(f));

/** "Recently added" window for the status facet (7 days). */
export const RECENTLY_ADDED_MS = 7 * 24 * 3600 * 1000;

/** Length bucket id for a duration (same boundaries as `length_bucket`). */
export function lengthBucket(durationMs: number): "micro" | "short" | "medium" | "long" {
  if (durationMs <= 999) return "micro";
  if (durationMs <= 2999) return "short";
  if (durationMs <= 8000) return "medium";
  return "long";
}

/** Loudness facet value id for a loudness profile. */
export function loudnessValue(profile: LoudnessProfile): string {
  return profile === "earRape" ? "ear-rape" : profile;
}

/** License facet value id (identical to the serialized enum). */
export function licenseValue(license: License): string {
  return license;
}

/** Content-rating facet value id. */
export function contentRatingValue(rating: ContentRating): string {
  return rating;
}

/** Context needed to compute the `status` facet of a clip. */
export interface StatusContext {
  /** Clips referenced by an enabled hotkey's `playClip` step. */
  hotkeyClipIds: ReadonlySet<string>;
  /** Clips that appear on any deck page. */
  deckClipIds: ReadonlySet<string>;
  now: number;
}

/** Stored + derived facet values of a clip (what the library's `clip_facets` returns). */
export function clipFacets(clip: Clip, ctx: StatusContext): Partial<Record<Facet, string[]>> {
  const out: Partial<Record<Facet, string[]>> = {};
  for (const [facet, values] of Object.entries(clip.tags) as [Facet, string[] | undefined][]) {
    if (values && values.length && !DERIVED.has(facet)) out[facet] = [...values];
  }
  out.length = [lengthBucket(clip.durationMs)];
  out.loudness = [loudnessValue(clip.loudnessProfile)];
  out.source = [clip.provenance?.sourceId ?? "local"];
  out.license = [licenseValue(clip.provenance?.license ?? "unknown")];
  out.contentRating = [contentRatingValue(clip.contentRating)];
  const status: string[] = [];
  if (clip.isFavorite) status.push("favorite");
  if (ctx.hotkeyClipIds.has(clip.id)) status.push("has-hotkey");
  if (ctx.deckClipIds.has(clip.id)) status.push("on-deck");
  if (ctx.now - clip.createdAt <= RECENTLY_ADDED_MS) status.push("recently-added");
  if (clip.playCount === 0) status.push("never-played");
  if (clip.misleading) status.push("misleading");
  out.status = status;
  return out;
}

/** Find the definition of a facet. */
export function facetDef(taxonomy: readonly FacetDef[], facet: Facet): FacetDef | undefined {
  return taxonomy.find((d) => d.facet === facet);
}

/** Find a value definition. */
export function facetValue(taxonomy: readonly FacetDef[], facet: Facet, id: string): FacetValue | undefined {
  return facetDef(taxonomy, facet)?.values.find((v) => v.id === id);
}

/** Display label of a facet value (falls back to the raw id for custom tags). */
export function valueLabel(taxonomy: readonly FacetDef[], facet: Facet, id: string): string {
  return facetValue(taxonomy, facet, id)?.label ?? id;
}

/** Display label of a facet. */
export function facetLabel(taxonomy: readonly FacetDef[], facet: Facet): string {
  return facetDef(taxonomy, facet)?.label ?? facet;
}

/** Should this facet be offered given the current category selection (`shownForCategories`)? */
export function facetVisibleFor(def: FacetDef, categories: readonly string[]): boolean {
  if (def.shownForCategories.length === 0) return true;
  return def.shownForCategories.some((c) => categories.includes(c));
}

/**
 * Shared empty selection. Store selectors must return it (not a fresh `[]`) for absent facets,
 * otherwise every store read yields a new reference and React re-renders forever.
 */
export const NO_VALUES: readonly string[] = Object.freeze([]);

/** A blank query (all defaults). */
export function emptyQuery(): ClipQuery {
  return { text: null, facets: {}, collectionId: null, sort: "relevance", limit: null, offset: null, visibility: null };
}

/** Count of selected values across all facets. */
export function selectionCount(facets: Partial<Record<Facet, string[]>>): number {
  return Object.values(facets).reduce((n, v) => n + (v?.length ?? 0), 0);
}

/** Copy a facet selection dropping empty facets. */
export function compactFacets(facets: Partial<Record<Facet, string[]>>): Partial<Record<Facet, string[]>> {
  const out: Partial<Record<Facet, string[]>> = {};
  for (const [f, v] of Object.entries(facets) as [Facet, string[] | undefined][]) {
    if (v && v.length) out[f] = [...v];
  }
  return out;
}
