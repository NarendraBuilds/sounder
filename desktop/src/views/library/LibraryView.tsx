/** Library view (PRD §12.1): sidebar filters, category rows, toolbar, bulk bar and the clip grid. */
import { useEffect, useState } from "react";
import type { Facet } from "../../bindings";
import { Icon } from "../../components/Icon";
import { selectionCount, valueLabel } from "../../lib/facets";
import { onFileDrop } from "../../lib/platform";
import { useData } from "../../store/data";
import { useLibrary } from "../../store/library";
import { useUi } from "../../store/ui";
import { BulkBar } from "./BulkBar";
import { CategoryBar } from "./CategoryBar";
import { ClipGrid } from "./ClipGrid";
import { FacetSidebar } from "./FacetSidebar";
import { FavoritesBoard } from "./FavoritesBoard";
import { importFromDialog, importPaths } from "./importer";
import { Toolbar } from "./Toolbar";

function ActiveFilters() {
  const query = useLibrary((s) => s.query);
  const taxonomy = useLibrary((s) => s.taxonomy);
  const toggle = useLibrary((s) => s.toggleFacet);
  const setCollection = useLibrary((s) => s.setCollection);
  const collections = useData((s) => s.collections);
  const col = collections.find((c) => c.id === query.collectionId);
  const entries = (Object.entries(query.facets) as [Facet, string[] | undefined][]).flatMap(([f, vs]) => (vs ?? []).map((v) => [f, v] as const));
  if (entries.length === 0 && !col) return null;
  return (
    <div className="active-filters" aria-label="Active filters">
      {col && (
        <button type="button" className="filter-pill" onClick={() => setCollection(null)} aria-label={`Remove collection filter ${col.name}`}>
          {col.emoji} {col.name} <Icon name="close" size={12} />
        </button>
      )}
      {entries.map(([f, v]) => (
        <button key={`${f}:${v}`} type="button" className="filter-pill" onClick={() => toggle(f, v)} aria-label={`Remove filter ${valueLabel(taxonomy, f, v)}`}>
          {valueLabel(taxonomy, f, v)} <Icon name="close" size={12} />
        </button>
      ))}
    </div>
  );
}

function EmptyState() {
  const query = useLibrary((s) => s.query);
  const setQuery = useLibrary((s) => s.setQuery);
  const setView = useUi((s) => s.setView);
  const openAgentVoiceLines = useUi((s) => s.openAgentVoiceLines);
  const agents = useData((s) => s.agents);
  const filtered = selectionCount(query.facets) > 0 || !!query.text || !!query.collectionId;
  if (filtered) {
    const agentIds = query.facets.agent ?? [];
    const valorant = (query.facets.category ?? []).includes("valorant") || agentIds.length > 0;
    const agent = agentIds.length === 1 ? agents.find((a) => a.id === agentIds[0]) : undefined;
    return (
      <div className="empty">
        <p className="empty-title">No clips match</p>
        <p>Try fewer filters or a different search.</p>
        {valorant && <p>Valorant voice lines aren't bundled with Sounder: add the ones you want from the Valorant Wiki in Explore → VALORANT agents.</p>}
        <div className="row-gap">
          {valorant && (
            <button type="button" className="btn btn-primary" onClick={() => openAgentVoiceLines(agent?.id ?? null)}>
              {agent ? `Get ${agent.name} voice lines` : "Browse voice lines in Explore → Agents"}
            </button>
          )}
          <button type="button" className="btn" onClick={() => setQuery({ sort: query.sort })}>
            Clear search & filters
          </button>
        </div>
      </div>
    );
  }
  return (
    <div className="empty">
      <p className="empty-title">Your library is empty</p>
      <p>Drop audio files here, import from a file, or grab sounds in Explore (Valorant voice lines are under Explore → VALORANT agents).</p>
      <div className="row-gap">
        <button type="button" className="btn btn-primary" onClick={() => void importFromDialog()}>
          Import files
        </button>
        <button type="button" className="btn" onClick={() => setView("explore")}>
          Open Explore
        </button>
        <button type="button" className="btn" onClick={() => openAgentVoiceLines(null)}>
          Valorant voice lines
        </button>
      </div>
    </div>
  );
}

/** Full-window overlay while files are dragged over the app. */
function useDropImport(): boolean {
  const [over, setOver] = useState(false);
  useEffect(
    () =>
      onFileDrop({
        onEnter: () => setOver(true),
        onLeave: () => setOver(false),
        onDrop: (paths) => {
          setOver(false);
          void importPaths(paths);
        },
      }),
    [],
  );
  return over;
}

/** Library view: sidebar, toolbar, filters, clip grid/list, bulk bar and file drop. */
export function LibraryView() {
  const page = useLibrary((s) => s.page);
  const query = useLibrary((s) => s.query);
  const clearSelection = useLibrary((s) => s.clearSelection);
  const selectAll = useLibrary((s) => s.selectAll);
  const dropping = useDropImport();
  const clips = page?.clips ?? [];
  const favMode = (query.facets.status ?? []).join() === "favorite" && selectionCount(query.facets) === 1 && query.sort === "favoriteOrder" && !query.text && !query.collectionId;

  return (
    <div
      className="library"
      onKeyDown={(e) => {
        const inField = (e.target as HTMLElement).closest("input, textarea, select");
        if (e.key === "Escape" && !inField) clearSelection();
        if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a" && !inField) {
          e.preventDefault();
          selectAll();
        }
      }}
    >
      <FacetSidebar />
      <section className="lib-main" aria-label="Clips">
        <Toolbar />
        <CategoryBar />
        <ActiveFilters />
        <BulkBar />
        {page && clips.length === 0 ? <EmptyState /> : favMode ? <FavoritesBoard clips={clips} /> : <ClipGrid clips={clips} />}
      </section>
      {dropping && (
        <div className="drop-overlay" aria-live="assertive">
          <Icon name="upload" size={40} />
          <p>Drop audio files or a .sounderpack to import</p>
        </div>
      )}
    </div>
  );
}
