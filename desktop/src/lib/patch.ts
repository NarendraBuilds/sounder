/**
 * Builds a minimal `ClipPatch` from an original clip and an edited draft: only changed fields are
 * set; tag changes list just the facets whose values changed (an empty list clears the facet).
 */
import type { Clip, ClipPatch, ClipSettings, Facet, Provenance } from "../bindings";
import { emptyPatch } from "./defaults";
import { isDerivedFacet } from "./facets";

/** Editable subset of a clip, as held by the clip editor. */
export interface ClipDraft {
  name: string;
  settings: ClipSettings;
  contentRating: Clip["contentRating"];
  loudnessProfile: Clip["loudnessProfile"];
  misleading: boolean;
  transcript: string | null;
  tags: Partial<Record<Facet, string[]>>;
  provenance: Provenance | null;
}

/** Draft initialized from a clip (deep-copied so edits never mutate the original). */
export function draftFromClip(clip: Clip): ClipDraft {
  const tags: Partial<Record<Facet, string[]>> = {};
  for (const [f, values] of Object.entries(clip.tags) as [Facet, string[] | undefined][]) {
    if (values) tags[f] = [...values];
  }
  return {
    name: clip.name,
    settings: { ...clip.settings },
    contentRating: clip.contentRating,
    loudnessProfile: clip.loudnessProfile,
    misleading: clip.misleading,
    transcript: clip.transcript,
    tags,
    provenance: clip.provenance ? { ...clip.provenance } : null,
  };
}

function sameSet(a: readonly string[] | undefined, b: readonly string[] | undefined): boolean {
  const x = new Set(a ?? []);
  const y = new Set(b ?? []);
  if (x.size !== y.size) return false;
  for (const v of x) if (!y.has(v)) return false;
  return true;
}

function sameSettings(a: ClipSettings, b: ClipSettings): boolean {
  return (Object.keys(a) as (keyof ClipSettings)[]).every((k) => a[k] === b[k]) &&
    (Object.keys(b) as (keyof ClipSettings)[]).every((k) => a[k] === b[k]);
}

function sameProvenance(a: Provenance | null, b: Provenance | null): boolean {
  if (a === null || b === null) return a === b;
  return (
    a.sourceId === b.sourceId &&
    a.sourceUrl === b.sourceUrl &&
    a.license === b.license &&
    a.attribution === b.attribution &&
    a.importedAt === b.importedAt
  );
}

/** Normalize a free-text transcript: trimmed, empty -> `null`. */
function normTranscript(t: string | null): string | null {
  const s = t?.trim() ?? "";
  return s === "" ? null : s;
}

/**
 * Minimal patch turning `original` into `draft`. Returns `null` when nothing changed.
 * Names are trimmed and an empty name is ignored (keeps the old one).
 */
export function buildClipPatch(original: Clip, draft: ClipDraft): ClipPatch | null {
  const patch = emptyPatch();
  let changed = false;

  const name = draft.name.trim();
  if (name !== "" && name !== original.name) {
    patch.name = name;
    changed = true;
  }
  if (!sameSettings(original.settings, draft.settings)) {
    patch.settings = { ...draft.settings };
    changed = true;
  }
  if (draft.contentRating !== original.contentRating) {
    patch.contentRating = draft.contentRating;
    changed = true;
  }
  if (draft.loudnessProfile !== original.loudnessProfile) {
    patch.loudnessProfile = draft.loudnessProfile;
    changed = true;
  }
  if (draft.misleading !== original.misleading) {
    patch.misleading = draft.misleading;
    changed = true;
  }
  const transcript = normTranscript(draft.transcript);
  if (transcript !== normTranscript(original.transcript)) {
    // `null` would mean "unchanged", so clearing is sent as an empty string.
    patch.transcript = transcript ?? "";
    changed = true;
  }

  const facets = new Set<Facet>([
    ...(Object.keys(original.tags) as Facet[]),
    ...(Object.keys(draft.tags) as Facet[]),
  ]);
  const tags: Partial<Record<Facet, string[]>> = {};
  let tagsChanged = false;
  for (const f of facets) {
    if (isDerivedFacet(f)) continue;
    if (!sameSet(original.tags[f], draft.tags[f])) {
      tags[f] = [...new Set(draft.tags[f] ?? [])];
      tagsChanged = true;
    }
  }
  if (tagsChanged) {
    patch.tags = tags;
    changed = true;
  }

  if (!sameProvenance(original.provenance, draft.provenance) && draft.provenance) {
    patch.provenance = { ...draft.provenance };
    changed = true;
  }

  return changed ? patch : null;
}

/** Apply a patch to a clip (pure; used by the mock backend). */
export function applyClipPatch(clip: Clip, patch: ClipPatch): Clip {
  const next: Clip = { ...clip, tags: { ...clip.tags }, settings: { ...clip.settings } };
  if (patch.name !== null && patch.name.trim() !== "") next.name = patch.name.trim();
  if (patch.settings !== null) next.settings = { ...patch.settings };
  if (patch.contentRating !== null) next.contentRating = patch.contentRating;
  if (patch.loudnessProfile !== null) next.loudnessProfile = patch.loudnessProfile;
  if (patch.misleading !== null) next.misleading = patch.misleading;
  if (patch.transcript !== null) next.transcript = patch.transcript.trim() === "" ? null : patch.transcript;
  if (patch.tags !== null) {
    for (const [f, values] of Object.entries(patch.tags) as [Facet, string[] | undefined][]) {
      if (isDerivedFacet(f)) continue;
      if (!values || values.length === 0) delete next.tags[f];
      else next.tags[f] = [...new Set(values)];
    }
  }
  if (patch.provenance !== null) next.provenance = { ...patch.provenance };
  return next;
}

/** Effective (trimmed, speed-adjusted) duration of a clip in ms. */
export function effectiveDurationMs(sourceDurationMs: number, settings: ClipSettings): number {
  const end = settings.endMs ?? sourceDurationMs;
  const span = Math.max(0, Math.min(end, sourceDurationMs) - Math.max(0, settings.startMs));
  return Math.round(span / Math.max(0.01, settings.speed));
}
