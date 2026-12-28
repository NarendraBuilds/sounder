/** Collections in the library sidebar: open, create manual, save the current filter as smart, deck toggle, delete. */
import type { Collection } from "../../bindings";
import { Icon } from "../../components/Icon";
import { api } from "../../lib/api";
import { selectionCount } from "../../lib/facets";
import { useData } from "../../store/data";
import { confirmDialog, promptDialog } from "../../store/dialogs";
import { useLibrary } from "../../store/library";
import { run } from "../../store/run";

/** Create a manual collection (optionally seeded with clips). Resolves the saved collection. */
export async function createManualCollection(clipIds: string[] = []): Promise<Collection | undefined> {
  const name = await promptDialog({ title: "New collection", label: "Name", placeholder: "Clutch moments" });
  if (!name) return undefined;
  const sort = useData.getState().collections.length;
  const saved = await run(
    api.saveCollection({ id: "", name, emoji: "📁", sort, onDeck: false, kind: { type: "manual", clipIds } }),
    { success: `Created “${name}”`, errorPrefix: "Couldn't create collection" },
  );
  if (saved) await useData.getState().loadCollections();
  return saved;
}

/** Number of clips in a manual collection (smart ones are computed by the core). */
function sizeLabel(c: Collection): string {
  return c.kind.type === "manual" ? String(c.kind.clipIds.length) : "smart";
}

/** Sidebar collections: open, create, save the current filter as smart, deck toggle, delete. */
export function CollectionsPanel() {
  const collections = useData((s) => s.collections);
  const loadCollections = useData((s) => s.loadCollections);
  const query = useLibrary((s) => s.query);
  const setCollection = useLibrary((s) => s.setCollection);
  const hasFilter = selectionCount(query.facets) > 0 || !!query.text;
  const sorted = [...collections].sort((a, b) => a.sort - b.sort || a.name.localeCompare(b.name));

  const saveSmart = async () => {
    const name = await promptDialog({
      title: "Save filter as smart collection",
      label: "Name",
      message: "Smart collections update automatically as clips match the current search and filters.",
    });
    if (!name) return;
    const smartQuery = { ...query, collectionId: null, limit: null, offset: null };
    const saved = await run(
      api.saveCollection({ id: "", name, emoji: "✨", sort: collections.length, onDeck: false, kind: { type: "smart", query: smartQuery } }),
      { success: `Saved smart collection “${name}”`, errorPrefix: "Couldn't save collection" },
    );
    if (saved) await loadCollections();
  };

  const toggleDeck = async (c: Collection) => {
    const saved = await run(api.saveCollection({ ...c, onDeck: !c.onDeck }), { errorPrefix: "Couldn't update collection" });
    if (saved) await loadCollections();
  };

  const remove = async (c: Collection) => {
    const ok = await confirmDialog({ title: `Delete “${c.name}”?`, message: "The clips stay in your library.", confirmLabel: "Delete", danger: true });
    if (!ok) return;
    if (query.collectionId === c.id) setCollection(null);
    await run(api.deleteCollection(c.id), { errorPrefix: "Couldn't delete collection" });
    await loadCollections();
  };

  return (
    <div className="collections">
      <div className="facets-head">
        <h4>Collections</h4>
        <button type="button" className="icon-btn" aria-label="New collection" title="New collection" onClick={() => void createManualCollection()}>
          <Icon name="plus" size={16} />
        </button>
      </div>
      <ul className="side-list">
        {sorted.map((c) => {
          const active = query.collectionId === c.id;
          return (
            <li key={c.id} className="collection-row">
              <button
                type="button"
                className={`side-item${active ? " active" : ""}`}
                aria-current={active ? "true" : undefined}
                onClick={() => setCollection(active ? null : c.id)}
              >
                <span aria-hidden="true">{c.emoji}</span>
                <span className="side-item-label">{c.name}</span>
                <span className="side-count">{sizeLabel(c)}</span>
              </button>
              <button
                type="button"
                className={`icon-btn deck-toggle${c.onDeck ? " on" : ""}`}
                aria-pressed={c.onDeck}
                aria-label={`Show “${c.name}” on the deck`}
                title={c.onDeck ? "On the phone deck" : "Not on the phone deck"}
                onClick={() => void toggleDeck(c)}
              >
                <Icon name="deck" size={14} />
              </button>
              <button type="button" className="icon-btn" aria-label={`Delete collection “${c.name}”`} title="Delete collection" onClick={() => void remove(c)}>
                <Icon name="trash" size={14} />
              </button>
            </li>
          );
        })}
      </ul>
      {hasFilter && (
        <button type="button" className="link-btn" onClick={() => void saveSmart()}>
          <Icon name="sparkles" size={14} /> Save filter as smart collection
        </button>
      )}
    </div>
  );
}
