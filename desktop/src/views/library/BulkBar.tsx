/** Actions for the multi-selection: tag, add to collection, export pack, delete. */
import { useRef, useState } from "react";
import type { Clip, Facet } from "../../bindings";
import { Chip } from "../../components/Chip";
import { ContextMenu, type MenuItem } from "../../components/ContextMenu";
import { Icon } from "../../components/Icon";
import { Modal } from "../../components/overlay";
import { SelectField, TextField } from "../../components/controls";
import { useAnchoredMenu } from "../../hooks/dom";
import { facetDef, STORED_FACETS } from "../../lib/facets";
import { plural } from "../../lib/format";
import { useData } from "../../store/data";
import { useLibrary } from "../../store/library";
import { addTags, addToCollection, deleteClips } from "./clipActions";
import { exportPack } from "./importer";

function BulkTagDialog({ clips, onClose }: { clips: Clip[]; onClose(): void }) {
  const taxonomy = useLibrary((s) => s.taxonomy);
  const facets = STORED_FACETS.filter((f) => f === "custom" || facetDef(taxonomy, f));
  const [facet, setFacet] = useState<Facet>("mood");
  const [values, setValues] = useState<string[]>([]);
  const [custom, setCustom] = useState("");
  const def = facetDef(taxonomy, facet);
  const toggle = (id: string) => setValues((v) => (v.includes(id) ? v.filter((x) => x !== id) : [...v, id]));
  const customValues = custom
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
  const all = facet === "custom" ? customValues : values;
  return (
    <Modal
      title={`Tag ${plural(clips.length, "clip")}`}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className="btn btn-primary"
            disabled={all.length === 0}
            onClick={() => {
              void addTags(clips, facet, all).then(onClose);
            }}
          >
            Add tags
          </button>
        </>
      }
    >
      <SelectField<Facet>
        label="Facet"
        value={facet}
        options={facets.map((f) => ({ value: f, label: facetDef(taxonomy, f)?.label ?? f }))}
        onChange={(f) => {
          setFacet(f);
          setValues([]);
        }}
      />
      {facet === "custom" ? (
        <TextField label="Custom tags (comma separated)" value={custom} onChange={setCustom} placeholder="clutch, stream-safe" autoFocus />
      ) : (
        <div className="chip-wrap" role="group" aria-label={def?.label ?? facet}>
          {(def?.values ?? []).map((v) => (
            <Chip key={v.id} size="sm" label={v.label} emoji={v.emoji} selected={values.includes(v.id)} onToggle={() => toggle(v.id)} />
          ))}
        </div>
      )}
    </Modal>
  );
}

/** Actions for the multi-selection: tag, add to collection, export pack, delete. */
export function BulkBar() {
  const selected = useLibrary((s) => s.selected);
  const page = useLibrary((s) => s.page);
  const clear = useLibrary((s) => s.clearSelection);
  const selectAll = useLibrary((s) => s.selectAll);
  const collections = useData((s) => s.collections);
  const [tagging, setTagging] = useState(false);
  const colBtn = useRef<HTMLButtonElement>(null);
  const menu = useAnchoredMenu();
  if (selected.length === 0) return null;
  const clips = (page?.clips ?? []).filter((c) => selected.includes(c.id));
  const items: MenuItem[] = [
    ...collections
      .filter((c) => c.kind.type === "manual")
      .map((c) => ({ label: `${c.emoji} ${c.name}`, onSelect: () => void addToCollection(c.id, selected) })),
    { label: "New collection…", onSelect: () => void addToCollection(null, selected) },
  ];
  return (
    <div className="bulk-bar" role="toolbar" aria-label="Selection actions">
      <span className="bulk-count" aria-live="polite">
        {plural(selected.length, "clip")} selected
      </span>
      <button type="button" className="btn btn-sm" onClick={() => setTagging(true)}>
        <Icon name="plus" size={14} /> Tag…
      </button>
      <button ref={colBtn} type="button" className="btn btn-sm" aria-haspopup="menu" onClick={() => menu.toggle(colBtn.current)}>
        <Icon name="folder" size={14} /> Add to collection
      </button>
      <button type="button" className="btn btn-sm" onClick={() => void exportPack(selected)}>
        <Icon name="download" size={14} /> Export pack
      </button>
      <button type="button" className="btn btn-sm btn-danger" onClick={() => void deleteClips(clips)}>
        <Icon name="trash" size={14} /> Delete
      </button>
      <span className="spacer" />
      {page && selected.length < page.clips.length && (
        <button type="button" className="link-btn" onClick={selectAll}>
          Select all {page.clips.length}
        </button>
      )}
      <button type="button" className="link-btn" onClick={clear}>
        Clear
      </button>
      {menu.pos && <ContextMenu label="Add to collection" x={menu.pos.x} y={menu.pos.y} items={items} onClose={menu.close} />}
      {tagging && <BulkTagDialog clips={clips} onClose={() => setTagging(false)} />}
    </div>
  );
}
