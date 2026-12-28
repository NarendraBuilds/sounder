/**
 * Per-facet tag chips (single-select facets replace, multi-select facets toggle) plus free-form
 * custom tags. Facets scoped to categories (meme type, Valorant facets) appear once a matching
 * category is chosen.
 */
import { useState } from "react";
import type { Facet, FacetDef } from "../../bindings";
import { Chip } from "../../components/Chip";
import { Icon } from "../../components/Icon";
import { facetVisibleFor, STORED_FACETS } from "../../lib/facets";
import { slugify } from "../../lib/format";

/** Clip tags keyed by facet. */
export type Tags = Partial<Record<Facet, string[]>>;

/** Toggle `value` in `facet` (replacing the value for single-select facets). */
export function toggleTag(tags: Tags, def: Pick<FacetDef, "facet" | "multi">, value: string): Tags {
  const cur = tags[def.facet] ?? [];
  const has = cur.includes(value);
  const next = has ? cur.filter((v) => v !== value) : def.multi ? [...cur, value] : [value];
  return { ...tags, [def.facet]: next };
}

/** Add custom tags from free text ("Clutch Moment, gg" → `clutch-moment`, `gg`), skipping duplicates. */
export function addCustomTags(tags: Tags, text: string): Tags {
  const cur = tags.custom ?? [];
  const add = text
    .split(",")
    .map(slugify)
    .filter((t) => t && !cur.includes(t));
  return add.length ? { ...tags, custom: [...cur, ...new Set(add)] } : tags;
}

function FacetChips({ def, tags, onChange }: { def: FacetDef; tags: Tags; onChange(tags: Tags): void }) {
  const selected = tags[def.facet] ?? [];
  const [open, setOpen] = useState(selected.length > 0 || def.facet === "category");
  // Hidden-by-default values (e.g. bass-boosted) are still taggable, and unknown selected ids stay visible.
  const known = new Set(def.values.map((v) => v.id));
  const extra = selected.filter((v) => !known.has(v));
  return (
    <details className="tag-facet" open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>
        {def.label}
        {selected.length > 0 && <span className="chip-count">{selected.length}</span>}
        {!def.multi && <span className="hint-inline">pick one</span>}
      </summary>
      <div className="chip-wrap" role="group" aria-label={def.label}>
        {def.values.map((v) => (
          <Chip key={v.id} size="sm" label={v.label} emoji={v.emoji} title={v.description ?? undefined} selected={selected.includes(v.id)} onToggle={() => onChange(toggleTag(tags, def, v.id))} />
        ))}
        {extra.map((id) => (
          <Chip key={id} size="sm" label={id} selected onToggle={() => onChange(toggleTag(tags, def, id))} />
        ))}
      </div>
    </details>
  );
}

function CustomTags({ tags, onChange }: { tags: Tags; onChange(tags: Tags): void }) {
  const [text, setText] = useState("");
  const custom = tags.custom ?? [];
  const commit = () => {
    if (!text.trim()) return;
    onChange(addCustomTags(tags, text));
    setText("");
  };
  return (
    <div className="tag-facet custom-tags">
      <div className="field-label" id="custom-tags-label">
        Custom tags
      </div>
      <div className="chip-wrap" role="list" aria-labelledby="custom-tags-label">
        {custom.map((t) => (
          <span key={t} role="listitem" className="chip chip-sm selected">
            <span className="chip-label">#{t}</span>
            <button type="button" className="chip-x" aria-label={`Remove tag ${t}`} onClick={() => onChange({ ...tags, custom: custom.filter((x) => x !== t) })}>
              <Icon name="close" size={12} />
            </button>
          </span>
        ))}
        <input
          className="tag-input"
          aria-label="Add custom tag"
          placeholder={custom.length ? "Add tag…" : "Add tags (comma separated)…"}
          value={text}
          onChange={(e) => setText(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" || e.key === ",") {
              e.preventDefault();
              commit();
            } else if (e.key === "Backspace" && !text && custom.length) {
              onChange({ ...tags, custom: custom.slice(0, -1) });
            }
          }}
          onBlur={commit}
        />
      </div>
    </div>
  );
}

/** Props for {@link TagEditor}. */
export interface TagEditorProps {
  taxonomy: readonly FacetDef[];
  tags: Tags;
  onChange(tags: Tags): void;
}

/**
 * After a category change, clear category-scoped facets that no longer apply (e.g. agent tags
 * when the clip stops being a Valorant clip). Cleared facets become `[]` so the patch removes them.
 */
export function pruneTags(prev: Tags, next: Tags, taxonomy: readonly FacetDef[]): Tags {
  const before = prev.category ?? [];
  const after = next.category ?? [];
  if (before.length === after.length && before.every((c) => after.includes(c))) return next;
  const out = { ...next };
  for (const def of taxonomy) {
    if (def.shownForCategories.length > 0 && (out[def.facet]?.length ?? 0) > 0 && !facetVisibleFor(def, after)) out[def.facet] = [];
  }
  return out;
}

/** Per-facet tag chips with suggestions and custom values. */
export function TagEditor({ taxonomy, tags, onChange }: TagEditorProps) {
  const cats = tags.category ?? [];
  const defs = STORED_FACETS.filter((f) => f !== "custom")
    .map((f) => taxonomy.find((d) => d.facet === f))
    .filter((d): d is FacetDef => !!d && d.values.length > 0 && facetVisibleFor(d, cats));
  const change = (next: Tags) => onChange(pruneTags(tags, next, taxonomy));
  return (
    <div className="tag-editor">
      {defs.map((d) => (
        <FacetChips key={d.facet} def={d} tags={tags} onChange={change} />
      ))}
      <CustomTags tags={tags} onChange={change} />
    </div>
  );
}
