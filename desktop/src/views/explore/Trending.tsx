/** Curated trending cards (metadata + links only; audio is never hosted — PRD FR-7.4). */
import type { ExploreFeed, Facet, SourceInfo, TrendingItem } from "../../bindings";
import { Icon } from "../../components/Icon";
import { valueLabel } from "../../lib/facets";
import { openExternal } from "../../lib/platform";
import { findSource } from "../../store/explore";
import { useLibrary } from "../../store/library";
import { useUi } from "../../store/ui";

/** Can items from this source be imported from their link? */
export function importable(source: SourceInfo | undefined): boolean {
  return !!source && source.enabled && (source.mode === "urlImport" || source.mode === "api");
}

function TrendingCard({ item, source }: { item: TrendingItem; source: SourceInfo | undefined }) {
  const taxonomy = useLibrary((s) => s.taxonomy);
  const openImport = useUi((s) => s.openImport);
  const tags = Object.entries(item.tags).flatMap(([facet, values]) => (values ?? []).map((v) => ({ facet, v })));
  return (
    <li className="trend card">
      <div className="trend-emoji" aria-hidden="true">
        {item.emoji ?? "🔥"}
      </div>
      <div className="trend-body">
        <h3 className="trend-title">{item.title}</h3>
        {item.description && <p className="hint">{item.description}</p>}
        <div className="chips small">
          <span className="chip static">{source?.name ?? item.sourceId}</span>
          <span className="chip static">{item.trendPeriod}</span>
          {tags.slice(0, 4).map(({ facet, v }) => (
            <span key={`${facet}:${v}`} className="chip static">
              {valueLabel(taxonomy, facet as Facet, v)}
            </span>
          ))}
        </div>
      </div>
      <div className="trend-actions">
        <button type="button" className="btn btn-sm" aria-label={`Open ${item.title} in the browser`} onClick={() => void openExternal(item.url)}>
          <Icon name="external" size={14} /> Open
        </button>
        {importable(source) && (
          <button type="button" className="btn btn-sm btn-primary" aria-label={`Import ${item.title}`} onClick={() => openImport(item.url)}>
            <Icon name="download" size={14} /> Import
          </button>
        )}
      </div>
    </li>
  );
}

/** Trending grid. */
export function Trending({ feed }: { feed: ExploreFeed }) {
  if (feed.trending.length === 0) return <p className="hint">Nothing trending right now.</p>;
  return (
    <ul className="trend-grid" aria-label="Trending">
      {feed.trending.map((item) => (
        <TrendingCard key={item.id} item={item} source={findSource(feed.sources, item.sourceId)} />
      ))}
    </ul>
  );
}
