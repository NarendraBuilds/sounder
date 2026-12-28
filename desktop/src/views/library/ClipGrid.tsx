/**
 * Virtualized clip grid / list (@tanstack/react-virtual). The grid virtualizes rows of tiles whose
 * column count follows the container width and the tile size setting. Arrow keys move focus.
 */
import { observeElementRect, useVirtualizer, type Virtualizer } from "@tanstack/react-virtual";
import { useCallback, useMemo, useRef, type KeyboardEvent } from "react";
import type { Clip } from "../../bindings";
import { ContextMenu } from "../../components/ContextMenu";
import { useAnchoredMenu, useElementWidth } from "../../hooks/dom";
import { useApp } from "../../store/app";
import { useData } from "../../store/data";
import { useLibrary } from "../../store/library";
import { clipMenuItems, hotkeyForClip, hotkeyLabels } from "./clipActions";
import { ClipRow, ClipTile } from "./ClipTile";

const GAP = 10;
const ROW_HEIGHT = 46;

/** Rect observer that falls back to the window size when layout reports 0 (tests, hidden panes). */
function observeRectWithFallback<T extends Element>(instance: Virtualizer<T, Element>, cb: (rect: { width: number; height: number }) => void) {
  return observeElementRect(instance, (rect) => {
    const h = typeof window !== "undefined" ? window.innerHeight || 800 : 800;
    const w = typeof window !== "undefined" ? window.innerWidth || 1200 : 1200;
    cb({ width: rect.width > 0 ? rect.width : w, height: rect.height > 0 ? rect.height : h });
  });
}

/** Columns that fit `width` for tiles of `tileSize`. */
export function gridColumns(width: number, tileSize: number): number {
  return Math.max(1, Math.floor((width + GAP) / (Math.max(64, tileSize) + GAP)));
}

/** Virtualized clip grid or list; arrow keys move focus. */
export function ClipGrid({ clips }: { clips: Clip[] }) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const width = useElementWidth(scrollRef, 960);
  const view = useApp((s) => s.state?.settings.ui.libraryView ?? "grid");
  const tileSize = useApp((s) => s.state?.settings.ui.tileSize ?? 112);
  const profileId = useApp((s) => s.state?.activeProfileId ?? null);
  const hotkeys = useData((s) => s.hotkeys);
  const collections = useData((s) => s.collections);
  const selected = useLibrary((s) => s.selected);
  const collectionId = useLibrary((s) => s.query.collectionId);
  const menu = useAnchoredMenu();
  const menuClip = useRef<Clip | null>(null);

  const labels = useMemo(() => hotkeyLabels(hotkeys, profileId), [hotkeys, profileId]);
  const selectedSet = useMemo(() => new Set(selected), [selected]);
  const cols = view === "grid" ? gridColumns(width - 8, tileSize) : 1;
  const rows = Math.ceil(clips.length / cols);
  const rowSize = view === "grid" ? tileSize + GAP : ROW_HEIGHT;

  const virtualizer = useVirtualizer({
    count: rows,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => rowSize,
    overscan: 4,
    initialRect: { width: 960, height: 720 },
    observeElementRect: observeRectWithFallback,
  });

  const { openAt } = menu;
  const openMenu = useCallback(
    (clip: Clip, x: number, y: number) => {
      menuClip.current = clip;
      openAt(x, y);
    },
    [openAt],
  );

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const target = e.target as HTMLElement;
    const cell = target.closest<HTMLElement>("[data-index]");
    if (!cell || !(target.classList.contains("tile-main") || target.classList.contains("row-main"))) return;
    const i = Number(cell.dataset.index);
    let next = i;
    if (e.key === "ArrowRight") next = i + 1;
    else if (e.key === "ArrowLeft") next = i - 1;
    else if (e.key === "ArrowDown") next = i + cols;
    else if (e.key === "ArrowUp") next = i - cols;
    else if (e.key === "Home" && e.ctrlKey) next = 0;
    else if (e.key === "End" && e.ctrlKey) next = clips.length - 1;
    else return;
    e.preventDefault();
    next = Math.max(0, Math.min(clips.length - 1, next));
    if (next === i) return;
    virtualizer.scrollToIndex(Math.floor(next / cols));
    const focus = () => scrollRef.current?.querySelector<HTMLElement>(`[data-index="${next}"] .tile-main, [data-index="${next}"] .row-main`)?.focus();
    focus();
    requestAnimationFrame(focus);
  };

  const items = virtualizer.getVirtualItems();
  const mc = menuClip.current ? (clips.find((c) => c.id === menuClip.current!.id) ?? menuClip.current) : null;

  return (
    <div
      ref={scrollRef}
      className={`clip-scroll view-${view}`}
      role="grid"
      aria-label="Clips"
      aria-rowcount={rows}
      aria-colcount={cols}
      aria-multiselectable="true"
      onKeyDown={onKeyDown}
    >
      <div className="clip-canvas" style={{ height: virtualizer.getTotalSize() }}>
        {items.map((row) => {
          const start = row.index * cols;
          const slice = clips.slice(start, start + cols);
          if (view === "list") {
            const clip = slice[0];
            if (!clip) return null;
            return (
              <div key={clip.id} className="v-row" style={{ transform: `translateY(${row.start}px)`, height: rowSize }}>
                <ClipRow clip={clip} index={start} selected={selectedSet.has(clip.id)} hotkeyLabel={labels.get(clip.id)} onMenu={openMenu} />
              </div>
            );
          }
          return (
            <div
              key={row.key}
              role="row"
              aria-rowindex={row.index + 1}
              className="v-row tile-row"
              style={{ transform: `translateY(${row.start}px)`, height: tileSize, gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))`, gap: GAP }}
            >
              {slice.map((clip, j) => (
                <ClipTile key={clip.id} clip={clip} index={start + j} selected={selectedSet.has(clip.id)} hotkeyLabel={labels.get(clip.id)} onMenu={openMenu} />
              ))}
            </div>
          );
        })}
      </div>
      {menu.pos && mc && (
        <ContextMenu
          label={`${mc.name} actions`}
          x={menu.pos.x}
          y={menu.pos.y}
          onClose={menu.close}
          items={clipMenuItems(mc, { collections, currentCollectionId: collectionId, hotkey: hotkeyForClip(hotkeys, mc.id, profileId) })}
        />
      )}
    </div>
  );
}
