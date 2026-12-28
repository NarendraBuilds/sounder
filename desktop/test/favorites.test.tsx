import { afterEach, describe, expect, test } from "bun:test";
import { fireEvent, screen } from "@testing-library/react";
import { FavoritesBoard } from "../src/views/library/FavoritesBoard";
import { actAsync, boot, renderUi, settle, shutdown } from "./helpers";

afterEach(shutdown);

/** Make `document.elementFromPoint` hit `cell` (happy-dom does no layout). */
function pointAt(cell: Element | null): () => void {
  const original = document.elementFromPoint;
  document.elementFromPoint = () => cell;
  return () => {
    document.elementFromPoint = original;
  };
}

describe("favorites board", () => {
  // HTML5 drag-and-drop never reaches the page on Windows (Tauri's native file drop owns the
  // WebView2 drop target), so the reorder must work from plain pointer events.
  test("dragging the grip onto another tile reorders with pointer events", async () => {
    const h = await boot();
    const favorites = h.mock.state.clips
      .filter((c) => c.isFavorite)
      .sort((a, b) => (a.favoriteOrder ?? 0) - (b.favoriteOrder ?? 0))
      .slice(0, 3);
    expect(favorites.length).toBe(3);
    const [first, second, third] = favorites.map((c) => c.id);
    await renderUi(<FavoritesBoard clips={favorites} />);

    const grip = screen.getByRole("button", { name: `Drag ${favorites[0]!.name}` });
    expect(grip.getAttribute("draggable")).toBeNull();
    const target = document.querySelector(`[data-fav-id="${third}"]`);
    expect(target).not.toBeNull();

    h.clearCalls();
    const restore = pointAt(target);
    try {
      await actAsync(() => fireEvent.pointerDown(grip, { button: 0, pointerId: 1 }));
      expect(document.querySelector(`[data-fav-id="${first}"]`)?.classList.contains("dragging")).toBe(true);
      await actAsync(() => fireEvent.pointerMove(grip, { pointerId: 1, clientX: 10, clientY: 10 }));
      expect(target?.classList.contains("drop-target")).toBe(true);
      await actAsync(() => fireEvent.pointerUp(grip, { button: 0, pointerId: 1, clientX: 10, clientY: 10 }));
      await settle();
    } finally {
      restore();
    }

    expect(h.calls("reorder_favorites").map((c) => c.clipIds)).toEqual([[second, third, first]]);
    expect(document.querySelector(".fav-cell.dragging")).toBeNull();
    // The grip press is not a tile press: nothing played.
    expect(h.calls("play_clip")).toEqual([]);
  });

  test("releasing outside the board or cancelling does not reorder", async () => {
    const h = await boot();
    const favorites = h.mock.state.clips.filter((c) => c.isFavorite).slice(0, 2);
    await renderUi(<FavoritesBoard clips={favorites} />);
    const grip = screen.getByRole("button", { name: `Drag ${favorites[0]!.name}` });

    h.clearCalls();
    const restore = pointAt(document.body);
    try {
      await actAsync(() => fireEvent.pointerDown(grip, { button: 0, pointerId: 1 }));
      await actAsync(() => fireEvent.pointerUp(grip, { button: 0, pointerId: 1 }));
      await actAsync(() => fireEvent.pointerDown(grip, { button: 0, pointerId: 2 }));
      await actAsync(() => fireEvent.pointerCancel(grip, { pointerId: 2 }));
      await settle();
    } finally {
      restore();
    }
    expect(h.calls("reorder_favorites")).toEqual([]);
    expect(document.querySelector(".fav-cell.dragging")).toBeNull();
  });
});
