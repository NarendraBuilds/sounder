/**
 * Favorites in their saved order with drag reordering (grip handle) and keyboard moves
 * (Alt+←/→). The order is what the deck's Favorites page shows.
 *
 * The drag uses pointer events, not HTML5 drag-and-drop: Tauri's native file drop (which the
 * library's import needs) replaces WebView2's drop target, so in-page HTML5 drags never get a
 * drop on Windows.
 */
import { useCallback, useMemo, useRef, useState, type PointerEvent } from "react";
import type { Clip } from "../../bindings";
import { ContextMenu } from "../../components/ContextMenu";
import { Icon } from "../../components/Icon";
import { useAnchoredMenu } from "../../hooks/dom";
import { capturePointer } from "../../hooks/hold";
import { api } from "../../lib/api";
import { useApp } from "../../store/app";
import { useData } from "../../store/data";
import { useLibrary } from "../../store/library";
import { run } from "../../store/run";
import { clipMenuItems, hotkeyForClip, hotkeyLabels } from "./clipActions";
import { ClipTile } from "./ClipTile";

/** Move `ids[from]` to position `to`. */
export function moveId(ids: readonly string[], from: number, to: number): string[] {
  if (from === to || from < 0 || from >= ids.length) return [...ids];
  const out = [...ids];
  const [id] = out.splice(from, 1);
  out.splice(Math.max(0, Math.min(out.length, to)), 0, id!);
  return out;
}

/** Id of the favorite cell under the viewport point, if any. */
function favoriteAt(x: number, y: number): string | null {
  return document.elementFromPoint(x, y)?.closest("[data-fav-id]")?.getAttribute("data-fav-id") ?? null;
}

/** Favorites in their saved order; reorder by dragging or with the keyboard. */
export function FavoritesBoard({ clips }: { clips: Clip[] }) {
  const hotkeys = useData((s) => s.hotkeys);
  const collections = useData((s) => s.collections);
  const profileId = useApp((s) => s.state?.activeProfileId ?? null);
  const tileSize = useApp((s) => s.state?.settings.ui.tileSize ?? 112);
  const selected = useLibrary((s) => s.selected);
  const labels = useMemo(() => hotkeyLabels(hotkeys, profileId), [hotkeys, profileId]);
  const [dragging, setDragging] = useState<string | null>(null);
  const [over, setOver] = useState<string | null>(null);
  const menu = useAnchoredMenu();
  const menuClip = useRef<Clip | null>(null);
  const { openAt } = menu;
  const openMenu = useCallback(
    (clip: Clip, x: number, y: number) => {
      menuClip.current = clip;
      openAt(x, y);
    },
    [openAt],
  );

  const commit = async (ids: string[]) => {
    const page = useLibrary.getState().page;
    if (page) {
      const byId = new Map(page.clips.map((c) => [c.id, c]));
      useLibrary.setState({ page: { ...page, clips: ids.map((id) => byId.get(id)).filter((c): c is Clip => !!c) } });
    }
    const ok = await run(api.reorderFavorites(ids), { errorPrefix: "Couldn't reorder favorites" });
    if (ok === undefined) void useLibrary.getState().refresh();
  };

  const ids = clips.map((c) => c.id);
  const mc = menuClip.current;

  const endDrag = () => {
    setDragging(null);
    setOver(null);
  };
  const onGripMove = (e: PointerEvent<HTMLElement>) => {
    if (!dragging) return;
    const target = favoriteAt(e.clientX, e.clientY);
    setOver(target && target !== dragging ? target : null);
  };
  const onGripUp = (e: PointerEvent<HTMLElement>) => {
    if (!dragging) return;
    const target = favoriteAt(e.clientX, e.clientY) ?? over;
    const from = ids.indexOf(dragging);
    const to = target ? ids.indexOf(target) : -1;
    endDrag();
    if (from >= 0 && to >= 0 && from !== to) void commit(moveId(ids, from, to));
  };

  return (
    <>
      <p className="sr-only" id="fav-help">
        Use the grip handle to drag, or focus a tile and press Alt+Left/Right to move it.
      </p>
      <div className="fav-board" role="grid" aria-label="Favorites (drag to reorder)" aria-describedby="fav-help" style={{ gridTemplateColumns: `repeat(auto-fill, minmax(${tileSize}px, 1fr))`, gridAutoRows: tileSize }}>
      {clips.map((clip, i) => (
        <div
          key={clip.id}
          role="row"
          data-fav-id={clip.id}
          className={`fav-cell${dragging === clip.id ? " dragging" : ""}${over === clip.id && dragging !== clip.id ? " drop-target" : ""}`}
          onKeyDown={(e) => {
            if (!e.altKey || (e.key !== "ArrowLeft" && e.key !== "ArrowRight")) return;
            e.preventDefault();
            e.stopPropagation();
            const to = e.key === "ArrowLeft" ? i - 1 : i + 1;
            if (to < 0 || to >= ids.length) return;
            void commit(moveId(ids, i, to)).then(() => {
              requestAnimationFrame(() => document.querySelector<HTMLElement>(`.fav-board [data-clip-id="${clip.id}"]`)?.focus());
            });
          }}
        >
          <span
            className="fav-grip"
            role="button"
            tabIndex={-1}
            aria-label={`Drag ${clip.name}`}
            style={{ touchAction: "none" }}
            onPointerDown={(e) => {
              if (e.button !== 0) return;
              // Not a tile press (that would play the clip), and no text selection while dragging.
              e.preventDefault();
              e.stopPropagation();
              capturePointer(e);
              setDragging(clip.id);
            }}
            onPointerMove={onGripMove}
            onPointerUp={onGripUp}
            onPointerCancel={endDrag}
          >
            <Icon name="grip" size={14} />
          </span>
          <ClipTile clip={clip} index={i} selected={selected.includes(clip.id)} hotkeyLabel={labels.get(clip.id)} onMenu={openMenu} />
        </div>
      ))}
      {menu.pos && mc && (
        <ContextMenu
          label={`${mc.name} actions`}
          x={menu.pos.x}
          y={menu.pos.y}
          onClose={menu.close}
          items={clipMenuItems(clips.find((c) => c.id === mc.id) ?? mc, { collections, currentCollectionId: null, hotkey: hotkeyForClip(hotkeys, mc.id, profileId) })}
        />
      )}
      </div>
    </>
  );
}
