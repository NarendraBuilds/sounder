/** Library sidebar: quick views, collections, facet filters with counts and visibility toggles. */
import { useState } from "react";
import type { FacetDef } from "../../bindings";
import { Chip } from "../../components/Chip";
import { Toggle } from "../../components/controls";
import { facetVisibleFor, NO_VALUES, selectionCount } from "../../lib/facets";
import { useApp } from "../../store/app";
import { useLibrary } from "../../store/library";
import { CollectionsPanel } from "./CollectionsPanel";
import { facetOptions, TOP_FACETS } from "./facetOptions";

const COLLAPSED_LIMIT = 8;

function FacetGroup({ def }: { def: FacetDef }) {
  const page = useLibrary((s) => s.page);
  const selected = useLibrary((s) => s.query.facets[def.facet]);
  const toggle = useLibrary((s) => s.toggleFacet);
  const setFacet = useLibrary((s) => s.setFacet);
  const [expanded, setExpanded] = useState(false);
  const [open, setOpen] = useState(() => (selected?.length ?? 0) > 0 || def.facet === "mood" || def.facet === "status");
  const options = facetOptions(def, page, selected);
  if (options.length === 0) return null;
  const visible = expanded ? options : options.slice(0, COLLAPSED_LIMIT);
  const n = selected?.length ?? 0;
  return (
    <details className="facet-group" open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>
        <span>{def.label}</span>
        {n > 0 && (
          <span className="facet-sel" aria-label={`${n} selected`}>
            {n}
          </span>
        )}
      </summary>
      <div className="facet-values" role="group" aria-label={def.label}>
        {visible.map((o) => (
          <Chip key={o.id} size="sm" label={o.label} emoji={o.emoji} count={o.count} selected={o.selected} title={o.description ?? undefined} onToggle={() => toggle(def.facet, o.id)} />
        ))}
      </div>
      <div className="facet-actions">
        {options.length > COLLAPSED_LIMIT && (
          <button type="button" className="link-btn" onClick={() => setExpanded(!expanded)}>
            {expanded ? "Show less" : `Show all ${options.length}`}
          </button>
        )}
        {n > 0 && (
          <button type="button" className="link-btn" onClick={() => setFacet(def.facet, [])}>
            Clear
          </button>
        )}
      </div>
    </details>
  );
}

function QuickViews() {
  const query = useLibrary((s) => s.query);
  const setQuery = useLibrary((s) => s.setQuery);
  const isFav = (query.facets.status ?? []).join() === "favorite" && query.sort === "favoriteOrder";
  const isAll = !query.collectionId && selectionCount(query.facets) === 0 && !query.text;
  const isRecent = query.sort === "recentlyPlayed" && !query.collectionId && selectionCount(query.facets) === 0;
  const items = [
    { id: "all", label: "All clips", emoji: "🗂️", active: isAll && !isRecent, apply: () => setQuery({}) },
    { id: "fav", label: "Favorites", emoji: "⭐", active: isFav, apply: () => setQuery({ facets: { status: ["favorite"] }, sort: "favoriteOrder" }) },
    { id: "recent", label: "Recently played", emoji: "🕘", active: isRecent, apply: () => setQuery({ sort: "recentlyPlayed" }) },
  ];
  return (
    <ul className="side-list" aria-label="Quick views">
      {items.map((i) => (
        <li key={i.id}>
          <button type="button" className={`side-item${i.active ? " active" : ""}`} aria-current={i.active ? "true" : undefined} onClick={i.apply}>
            <span aria-hidden="true">{i.emoji}</span>
            <span className="side-item-label">{i.label}</span>
          </button>
        </li>
      ))}
    </ul>
  );
}

function VisibilityToggles() {
  const lib = useApp((s) => s.state?.settings.library);
  const update = useApp((s) => s.updateSettings);
  if (!lib) return null;
  return (
    <div className="visibility" role="group" aria-label="Visibility">
      <h4>Visibility</h4>
      <Toggle label="Show explicit" checked={lib.showExplicit} onChange={(v) => void update((d) => void (d.library.showExplicit = v))} />
      <Toggle label="Show ear-rape" checked={lib.showEarRape} onChange={(v) => void update((d) => void (d.library.showEarRape = v))} />
      <Toggle
        label="Misleading in competitive"
        checked={lib.showMisleadingInCompetitive}
        onChange={(v) => void update((d) => void (d.library.showMisleadingInCompetitive = v))}
        hint="Fake spike beeps & footsteps stay hidden in competitive profiles unless enabled."
      />
    </div>
  );
}

/** Library sidebar: quick views, collections, facet filters with counts and visibility toggles. */
export function FacetSidebar() {
  const taxonomy = useLibrary((s) => s.taxonomy);
  const categories = useLibrary((s) => s.query.facets.category ?? NO_VALUES);
  const count = useLibrary((s) => selectionCount(s.query.facets));
  const clear = useLibrary((s) => s.clearFacets);
  const defs = taxonomy.filter((d) => !TOP_FACETS.has(d.facet) && facetVisibleFor(d, categories));
  return (
    <aside className="lib-sidebar" aria-label="Library filters">
      <QuickViews />
      <CollectionsPanel />
      <div className="facets">
        <div className="facets-head">
          <h4>Filters</h4>
          {count > 0 && (
            <button type="button" className="link-btn" onClick={clear}>
              Clear all ({count})
            </button>
          )}
        </div>
        {defs.map((d) => (
          <FacetGroup key={d.facet} def={d} />
        ))}
      </div>
      <VisibilityToggles />
    </aside>
  );
}
