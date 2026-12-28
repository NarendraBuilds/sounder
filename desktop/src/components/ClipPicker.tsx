/** Search-as-you-type clip chooser (macro steps). Searches the whole library, hidden content included. */
import { useEffect, useId, useState } from "react";
import type { Clip, ClipQuery } from "../bindings";
import { useDebouncedValue } from "../hooks/timing";
import { api } from "../lib/api";
import { emptyQuery } from "../lib/facets";
import { formatDuration } from "../lib/format";
import { useClipCache, useClipLabel } from "../store/clips";
import { run } from "../store/run";

/** Results per search. */
const PICKER_LIMIT = 8;

/** Query used by the picker: everything visible, best matches first. */
export function pickerQuery(text: string): ClipQuery {
  return { ...emptyQuery(), text: text.trim() || null, sort: text.trim() ? "relevance" : "mostPlayed", limit: PICKER_LIMIT, visibility: { showExplicit: true, showEarRape: true, hideMisleading: false } };
}

/** Props for {@link ClipPicker}. */
export interface ClipPickerProps {
  label: string;
  value: string;
  onChange(clipId: string): void;
}

/** Searchable clip selector used by macro steps. */
export function ClipPicker({ label, value, onChange }: ClipPickerProps) {
  const id = useId();
  const current = useClipLabel(value);
  const ensure = useClipCache((s) => s.ensure);
  const remember = useClipCache((s) => s.remember);
  const [open, setOpen] = useState(!value);
  const [text, setText] = useState("");
  const q = useDebouncedValue(text, 150);
  const [results, setResults] = useState<Clip[]>([]);

  useEffect(() => {
    if (value) ensure([value]);
  }, [value, ensure]);

  useEffect(() => {
    if (!open) return;
    let live = true;
    void run(api.queryClips(pickerQuery(q)), { silent: true }).then((page) => {
      if (live && page) setResults(page.clips);
    });
    return () => {
      live = false;
    };
  }, [q, open]);

  if (!open) {
    return (
      <div className="clip-picker">
        <span className="field-label">{label}</span>
        <button type="button" className="clip-pick-current" onClick={() => setOpen(true)} aria-label={`${label}: ${current?.name ?? "choose a clip"} (change)`}>
          <span aria-hidden="true">{current?.emoji ?? "❔"}</span> {current?.name ?? "Loading…"}
          <span className="link-btn">Change</span>
        </button>
      </div>
    );
  }
  return (
    <div className="clip-picker open">
      <label htmlFor={id} className="field-label">
        {label}
      </label>
      <input id={id} type="search" placeholder="Search clips…" value={text} onChange={(e) => setText(e.currentTarget.value)} autoComplete="off" />
      <ul className="clip-pick-list" aria-label={`${label} results`}>
        {results.map((c) => (
          <li key={c.id}>
            <button
              type="button"
              onClick={() => {
                remember([c]);
                onChange(c.id);
                setOpen(false);
                setText("");
              }}
            >
              <span aria-hidden="true">{c.settings.emoji}</span> {c.name} <span className="muted">{formatDuration(c.durationMs)}</span>
            </button>
          </li>
        ))}
        {results.length === 0 && <li className="muted">No clips found</li>}
      </ul>
      {value && (
        <button type="button" className="link-btn" onClick={() => setOpen(false)}>
          Keep {current?.name ?? "current clip"}
        </button>
      )}
    </div>
  );
}
