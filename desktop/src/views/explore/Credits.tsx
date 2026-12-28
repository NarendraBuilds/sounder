/** Attribution list for Creative-Commons BY clips (required by the license). */
import { useEffect, useState } from "react";
import type { Clip, ClipQuery } from "../../bindings";
import { api } from "../../lib/api";
import { emptyQuery } from "../../lib/facets";
import { LICENSE_LABELS } from "../../lib/labels";
import { openExternal } from "../../lib/platform";
import { useApp } from "../../store/app";
import { run } from "../../store/run";

/** Licenses that require attribution. */
export const ATTRIBUTION_LICENSES = ["ccBy", "ccByNc"] as const;

/**
 * Query for every clip that needs a credit, hidden content included. Unpaged (`limit: null`):
 * the core clamps explicit limits to 500, and every attributed clip must be listed.
 */
export function creditsQuery(): ClipQuery {
  return { ...emptyQuery(), facets: { license: [...ATTRIBUTION_LICENSES] }, sort: "name", limit: null, visibility: { showExplicit: true, showEarRape: true, hideMisleading: false } };
}

/** Text of one credit line. */
export function creditLine(clip: Clip): string {
  const p = clip.provenance;
  return p?.attribution?.trim() || `“${clip.name}” — ${p ? LICENSE_LABELS[p.license] : "license unknown"}${p?.sourceUrl ? ` (${p.sourceUrl})` : ""}`;
}

/** Attribution list for clips under CC BY licenses. */
export function Credits() {
  const version = useApp((s) => s.state?.libraryVersion);
  const [clips, setClips] = useState<Clip[] | null>(null);
  useEffect(() => {
    let live = true;
    void run(api.queryClips(creditsQuery()), { silent: true }).then((page) => {
      if (live) setClips(page?.clips ?? []);
    });
    return () => {
      live = false;
    };
  }, [version]);

  if (clips === null) return <p className="hint">Loading credits…</p>;
  if (clips.length === 0) return <p className="hint">No clips need attribution yet. Clips imported under CC BY licenses are credited here.</p>;
  return (
    <ul className="credits" aria-label="Credits">
      {clips.map((c) => (
        <li key={c.id}>
          <span aria-hidden="true">{c.settings.emoji}</span> <span>{creditLine(c)}</span>
          {c.provenance?.sourceUrl && (
            <button type="button" className="link-btn" aria-label={`Open source of ${c.name}`} onClick={() => void openExternal(c.provenance!.sourceUrl!)}>
              Source
            </button>
          )}
        </li>
      ))}
    </ul>
  );
}
