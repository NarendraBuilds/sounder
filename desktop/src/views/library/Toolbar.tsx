/** Library toolbar: debounced search, sort, grid/list, tile size, import buttons. */
import { useEffect, useRef, useState } from "react";
import type { SortOrder } from "../../bindings";
import { Icon } from "../../components/Icon";
import { useDebouncedCallback, useDebouncedValue } from "../../hooks/timing";
import { useApp } from "../../store/app";
import { useLibrary } from "../../store/library";
import { importFromDialog, importPackFromDialog } from "./importer";

/** Sort options in menu order. */
export const SORT_OPTIONS: { value: SortOrder; label: string }[] = [
  { value: "relevance", label: "Relevance" },
  { value: "name", label: "Name" },
  { value: "recentlyAdded", label: "Recently added" },
  { value: "recentlyPlayed", label: "Recently played" },
  { value: "mostPlayed", label: "Most played" },
  { value: "duration", label: "Duration" },
  { value: "favoriteOrder", label: "Favorites order" },
];

/** Search debounce, ms. */
export const SEARCH_DEBOUNCE_MS = 200;

function SearchBox() {
  const text = useLibrary((s) => s.query.text ?? "");
  const setText = useLibrary((s) => s.setText);
  const [value, setValue] = useState(text);
  const debounced = useDebouncedValue(value, SEARCH_DEBOUNCE_MS);
  const input = useRef<HTMLInputElement>(null);
  const lastSent = useRef(text);

  useEffect(() => {
    if (debounced !== lastSent.current) {
      lastSent.current = debounced;
      setText(debounced);
    }
  }, [debounced, setText]);

  // External query changes (quick views, Explore → agent) replace the box contents.
  useEffect(() => {
    if (text !== lastSent.current) {
      lastSent.current = text;
      setValue(text);
    }
  }, [text]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        input.current?.focus();
        input.current?.select();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <div className="search">
      <Icon name="search" size={16} />
      <input
        ref={input}
        type="search"
        aria-label="Search clips"
        placeholder="Search names, tags, transcripts…  (Ctrl+F)"
        value={value}
        onChange={(e) => setValue(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape" && value) {
            e.stopPropagation();
            setValue("");
          }
          if (e.key === "Enter") {
            lastSent.current = value;
            setText(value);
          }
        }}
      />
    </div>
  );
}

/** Library toolbar: debounced search, sort, grid/list, tile size and import buttons. */
export function Toolbar() {
  const sort = useLibrary((s) => s.query.sort);
  const setSort = useLibrary((s) => s.setSort);
  const total = useLibrary((s) => s.page?.total ?? 0);
  const loading = useLibrary((s) => s.loading);
  const ui = useApp((s) => s.state?.settings.ui);
  const update = useApp((s) => s.updateSettings);
  const saveTile = useDebouncedCallback((size: number) => void update((d) => void (d.ui.tileSize = size)), 300);
  const [tile, setTile] = useState(ui?.tileSize ?? 112);
  useEffect(() => setTile(ui?.tileSize ?? 112), [ui?.tileSize]);
  const view = ui?.libraryView ?? "grid";

  return (
    <div className="lib-toolbar">
      <SearchBox />
      <span className="result-count" aria-live="polite">
        {loading ? "Searching…" : `${total} clip${total === 1 ? "" : "s"}`}
      </span>
      <label className="inline-field">
        <span>Sort</span>
        <select aria-label="Sort clips" value={sort} onChange={(e) => setSort(e.currentTarget.value as SortOrder)}>
          {SORT_OPTIONS.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
        </select>
      </label>
      <div className="segmented" role="group" aria-label="Layout">
        <button type="button" aria-pressed={view === "grid"} aria-label="Grid view" onClick={() => void update((d) => void (d.ui.libraryView = "grid"))}>
          <Icon name="grid" size={16} />
        </button>
        <button type="button" aria-pressed={view === "list"} aria-label="List view" onClick={() => void update((d) => void (d.ui.libraryView = "list"))}>
          <Icon name="list" size={16} />
        </button>
      </div>
      {view === "grid" && (
        <input
          className="tile-size"
          type="range"
          min={80}
          max={200}
          step={8}
          value={tile}
          aria-label="Tile size"
          onChange={(e) => {
            const v = Number(e.currentTarget.value);
            setTile(v);
            useApp.setState((s) => (s.state ? { state: { ...s.state, settings: { ...s.state.settings, ui: { ...s.state.settings.ui, tileSize: v } } } } : s));
            saveTile(v);
          }}
        />
      )}
      <button type="button" className="btn btn-primary" onClick={() => void importFromDialog()}>
        <Icon name="upload" size={16} /> Import
      </button>
      <button type="button" className="btn" onClick={() => void importPackFromDialog()} title="Import a .sounderpack">
        <Icon name="folder" size={16} /> Pack
      </button>
    </div>
  );
}
