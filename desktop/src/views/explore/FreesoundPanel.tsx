/** Freesound search (official API, needs a key): `<audio>` previews and import with attribution. */
import { useState, type FormEvent } from "react";
import type { FreesoundHit } from "../../bindings";
import { Badge } from "../../components/controls";
import { Icon } from "../../components/Icon";
import { api } from "../../lib/api";
import { defaultImportOptions } from "../../lib/defaults";
import { formatDuration, plural } from "../../lib/format";
import { LICENSE_LABELS } from "../../lib/labels";
import { openExternal } from "../../lib/platform";
import { useApp } from "../../store/app";
import { useImports } from "../../store/live";
import { errorText, run } from "../../store/run";
import { useUi } from "../../store/ui";
import { reportImport } from "../library/importer";
import { ImportProgressBar } from "./ImportUrlDialog";

/** Import options for a Freesound hit (license + attribution travel with the clip). */
export function freesoundImportOptions(hit: FreesoundHit, trimSilence: boolean) {
  return defaultImportOptions({ name: hit.name, sourceId: "freesound", sourceUrl: hit.pageUrl, license: hit.license, attribution: hit.attribution, trimSilence, tags: { category: ["sfx"] } });
}

function HitRow({ hit }: { hit: FreesoundHit }) {
  const progress = useImports((s) => s.progress[hit.pageUrl]);
  const autoTrim = useApp((s) => s.state?.settings.library.autoTrimSilence ?? true);
  const [state, setState] = useState<"idle" | "busy" | "done">("idle");
  const importHit = async () => {
    setState("busy");
    const result = await run(api.importFreesound(hit, freesoundImportOptions(hit, autoTrim)), { errorPrefix: `Couldn't import “${hit.name}”` });
    useImports.getState().clear(hit.pageUrl);
    if (result) reportImport([result]);
    setState(result?.clip ? "done" : "idle");
  };
  return (
    <li className="fs-hit card">
      <div className="fs-main">
        <span className="fs-name">{hit.name}</span>
        <span className="hint">
          by {hit.username} · {formatDuration(Math.round(hit.durationS * 1000))}
        </span>
        <div className="chips small">
          <Badge tone={hit.license === "cc0" ? "good" : "accent"}>{LICENSE_LABELS[hit.license]}</Badge>
          {hit.tags.slice(0, 5).map((t) => (
            <span key={t} className="chip static">
              {t}
            </span>
          ))}
        </div>
      </div>
      <audio controls preload="none" src={hit.previewUrl} aria-label={`Preview ${hit.name}`} />
      <div className="fs-actions">
        <button type="button" className="link-btn" aria-label={`Open ${hit.name} on Freesound`} onClick={() => void openExternal(hit.pageUrl)}>
          Page <Icon name="external" size={12} />
        </button>
        <button type="button" className="btn btn-sm btn-primary" disabled={state !== "idle"} aria-label={`Import ${hit.name}`} onClick={() => void importHit()}>
          {state === "done" ? (
            <>
              <Icon name="check" size={14} /> Imported
            </>
          ) : state === "busy" ? (
            "Importing…"
          ) : (
            <>
              <Icon name="download" size={14} /> Import
            </>
          )}
        </button>
      </div>
      {progress && state === "busy" && <ImportProgressBar progress={progress} />}
      {hit.license !== "cc0" && <p className="hint attribution">Credit: {hit.attribution}</p>}
    </li>
  );
}

/** Freesound search with previews and one-click import. */
export function FreesoundPanel() {
  const hasKey = useApp((s) => Boolean(s.state?.settings.integrations.freesoundApiKey?.trim()));
  const openSettings = useUi((s) => s.openSettings);
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<FreesoundHit[]>([]);
  const [count, setCount] = useState<number | null>(null);
  const [page, setPage] = useState(1);
  const [searched, setSearched] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (!hasKey) {
    return (
      <div className="callout">
        <p>
          <strong>Freesound</strong> has 600k+ Creative-Commons sounds. Searching needs a free API key.
        </p>
        <button type="button" className="btn" onClick={() => openSettings("integrations")}>
          Add a Freesound API key
        </button>
      </div>
    );
  }

  const search = async (q: string, p: number) => {
    setBusy(true);
    setError(null);
    try {
      const res = await api.freesoundSearch(q, p);
      setHits((h) => (p === 1 ? res.hits : [...h, ...res.hits]));
      setCount(res.count);
      setPage(p);
      setSearched(q);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (query.trim()) void search(query.trim(), 1);
  };

  return (
    <div className="freesound">
      <form className="search-row" role="search" onSubmit={submit}>
        <input type="search" aria-label="Search Freesound" placeholder="Search Freesound (e.g. airhorn, whoosh)" value={query} onChange={(e) => setQuery(e.currentTarget.value)} />
        <button type="submit" className="btn btn-primary" disabled={busy || !query.trim()}>
          <Icon name="search" size={16} /> Search
        </button>
      </form>
      {error && (
        <p className="field-error" role="alert">
          {error}
        </p>
      )}
      {count !== null && (
        <p className="hint" aria-live="polite">
          {plural(count, "result")} for “{searched}”
        </p>
      )}
      <ul className="fs-hits" aria-label="Freesound results">
        {hits.map((h) => (
          <HitRow key={h.id} hit={h} />
        ))}
      </ul>
      {count !== null && hits.length < count && (
        <button type="button" className="btn" disabled={busy} onClick={() => void search(searched, page + 1)}>
          {busy ? "Loading…" : "Load more"}
        </button>
      )}
    </div>
  );
}
