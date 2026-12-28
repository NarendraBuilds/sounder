/** Explore view (PRD FR-7.x): paste-a-link import, trending, Freesound, agents, sources, tools and credits. */
import { useEffect, useState, type FormEvent, type KeyboardEvent } from "react";
import { Badge, Section } from "../../components/controls";
import { Icon } from "../../components/Icon";
import { useExplore } from "../../store/explore";
import { useUi, type ExploreTab } from "../../store/ui";
import { AgentsBrowser } from "./AgentsBrowser";
import { Credits } from "./Credits";
import { FreesoundPanel } from "./FreesoundPanel";
import { SourcesList, ToolsPanel } from "./SourcesPanel";
import { Trending } from "./Trending";

/** Normalize a pasted link: trims, adds `https://` to bare hosts; `null` when it isn't a web URL. */
export function normalizeUrl(text: string): string | null {
  const t = text.trim();
  if (!t) return null;
  const withScheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(t) ? t : `https://${t}`;
  try {
    const u = new URL(withScheme);
    if (u.protocol !== "http:" && u.protocol !== "https:") return null;
    if (!u.hostname.includes(".")) return null;
    return u.toString();
  } catch {
    return null;
  }
}

/** Paste-a-link box → import dialog. */
export function UrlBox() {
  const openImport = useUi((s) => s.openImport);
  const [text, setText] = useState("");
  const [error, setError] = useState<string | null>(null);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const url = normalizeUrl(text);
    if (!url) {
      setError("Paste a web link (https://…)");
      return;
    }
    setError(null);
    setText("");
    openImport(url);
  };
  return (
    <form className="url-box card" onSubmit={submit}>
      <label htmlFor="explore-url" className="field-label">
        Import from a link
      </label>
      <div className="search-row">
        <input
          id="explore-url"
          type="url"
          inputMode="url"
          placeholder="Paste a Myinstants, YouTube, TikTok, Freesound or direct audio link"
          value={text}
          onChange={(e) => setText(e.currentTarget.value)}
          aria-invalid={error ? true : undefined}
          aria-describedby={error ? "explore-url-error" : undefined}
        />
        <button type="submit" className="btn btn-primary" disabled={!text.trim()}>
          <Icon name="link" size={16} /> Import
        </button>
      </div>
      {error && (
        <p id="explore-url-error" className="field-error">
          {error}
        </p>
      )}
    </form>
  );
}

const TABS: readonly { id: ExploreTab; label: string }[] = [
  { id: "trending", label: "Trending" },
  { id: "freesound", label: "Freesound" },
  { id: "agents", label: "VALORANT agents" },
  { id: "sources", label: "Sources & tools" },
  { id: "credits", label: "Credits" },
];

/** Explore view: URL import, trending, Freesound, VALORANT agents, sources, tools and credits. */
export function ExploreView() {
  const feed = useExplore((s) => s.feed);
  const loading = useExplore((s) => s.loading);
  const loadFeed = useExplore((s) => s.loadFeed);
  const tab = useUi((s) => s.exploreTab);
  const setTab = useUi((s) => s.setExploreTab);

  useEffect(() => {
    if (!useExplore.getState().feed) void loadFeed();
  }, [loadFeed]);

  const onTabKey = (e: KeyboardEvent, i: number) => {
    const dir = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (!dir) return;
    e.preventDefault();
    const next = TABS[(i + dir + TABS.length) % TABS.length]!;
    setTab(next.id);
    document.getElementById(`explore-tab-${next.id}`)?.focus();
  };

  return (
    <div className="view explore-view">
      <header className="view-head">
        <h1>Explore</h1>
        {feed?.offline && (
          <Badge tone="warn" title="The online feed couldn't be fetched">
            Offline copy
          </Badge>
        )}
        {feed && <span className="hint">Updated {feed.updatedAt}</span>}
        <button type="button" className="btn btn-sm" disabled={loading} onClick={() => void loadFeed(true)}>
          <Icon name="refresh" size={14} /> {loading ? "Refreshing…" : "Refresh"}
        </button>
      </header>
      <UrlBox />
      <div className="tabs" role="tablist" aria-label="Explore sections">
        {TABS.map((t, i) => (
          <button
            key={t.id}
            id={`explore-tab-${t.id}`}
            type="button"
            role="tab"
            aria-selected={tab === t.id}
            aria-controls={`explore-panel-${t.id}`}
            tabIndex={tab === t.id ? 0 : -1}
            onClick={() => setTab(t.id)}
            onKeyDown={(e) => onTabKey(e, i)}
          >
            {t.label}
          </button>
        ))}
      </div>
      <div id={`explore-panel-${tab}`} role="tabpanel" aria-labelledby={`explore-tab-${tab}`} className="tab-panel">
        {tab === "trending" && (feed ? <Trending feed={feed} /> : <p className="hint">{loading ? "Loading…" : "Couldn't load the feed."}</p>)}
        {tab === "freesound" && <FreesoundPanel />}
        {tab === "agents" && <AgentsBrowser />}
        {tab === "sources" && (
          <>
            <Section title="Sources" description="Sounder never re-hosts audio. Personal-use imports stay on your PC.">
              {feed ? <SourcesList sources={feed.sources} /> : <p className="hint">{loading ? "Loading…" : "Couldn't load sources."}</p>}
            </Section>
            <ToolsPanel />
          </>
        )}
        {tab === "credits" && <Credits />}
      </div>
    </div>
  );
}
