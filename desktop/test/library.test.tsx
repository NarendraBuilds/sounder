import { afterEach, describe, expect, test } from "bun:test";
import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import type { ClipQuery } from "../src/bindings";
import { gridColumns } from "../src/views/library/ClipGrid";
import { LibraryView } from "../src/views/library/LibraryView";
import { useLibrary } from "../src/store/library";
import { actAsync, boot, renderUi, settle, shutdown } from "./helpers";

afterEach(shutdown);

/** Names of the clips currently rendered as tiles. */
function tileNames(): string[] {
  const grid = screen.getByRole("grid", { name: "Clips" });
  return Array.from(grid.querySelectorAll<HTMLElement>(".tile-name")).map((el) => el.textContent ?? "");
}

function lastQuery(calls: { query: ClipQuery }[]): ClipQuery {
  const last = calls.at(-1);
  if (!last) throw new Error("no query_clips call");
  return last.query;
}

describe("library filters", () => {
  test("category -> meme-type chips narrow the query and the rendered tiles", async () => {
    const h = await boot();
    await renderUi(<LibraryView />);
    expect(tileNames().length).toBeGreaterThan(0);
    expect(screen.queryByRole("group", { name: "Meme type" }) === null).toBe(true);

    h.clearCalls();
    await actAsync(() => fireEvent.click(within(screen.getByRole("group", { name: "Category" })).getByRole("button", { name: /^Memes/ })));
    expect(lastQuery(h.calls("query_clips")).facets).toEqual({ category: ["memes"] });

    const memeRow = await screen.findByRole("group", { name: "Meme type" });
    const reaction = within(memeRow).getByRole("button", { name: /^Reaction/ });
    expect(reaction.getAttribute("aria-pressed")).toBe("false");
    await actAsync(() => fireEvent.click(reaction));
    expect(lastQuery(h.calls("query_clips")).facets).toEqual({ category: ["memes"], memeType: ["reaction"] });
    expect(within(memeRow).getByRole("button", { name: /^Reaction/ }).getAttribute("aria-pressed")).toBe("true");

    const expected = h.mock.state.clips.filter((c) => c.tags.memeType?.includes("reaction") && c.tags.category?.includes("memes"));
    const shown = tileNames();
    expect(shown.length).toBeGreaterThan(0);
    for (const name of shown) expect(expected.map((c) => c.name)).toContain(name);
    expect(screen.getByLabelText("Active filters").textContent).toContain("Reaction");

    // The active-filter pill removes the facet again.
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /Remove filter Reaction/ })));
    expect(lastQuery(h.calls("query_clips")).facets).toEqual({ category: ["memes"] });
  });

  test("Valorant -> agent picker (grouped by role) filters by agent, plus line-type chips", async () => {
    const h = await boot();
    await renderUi(<LibraryView />);
    await actAsync(() => fireEvent.click(within(screen.getByRole("group", { name: "Category" })).getByRole("button", { name: /^Valorant/ })));

    const picker = await screen.findByRole("group", { name: "Valorant agents" });
    // Role headers group the agents.
    expect(within(picker).getByRole("button", { name: /Duelist/ })).toBeTruthy();
    expect(screen.getByRole("group", { name: "Line type" })).toBeTruthy();

    const jett = within(picker).getByRole("button", { name: /^Jett \(\d+\)$/ });
    h.clearCalls();
    await actAsync(() => fireEvent.click(jett));
    expect(lastQuery(h.calls("query_clips")).facets).toEqual({ category: ["valorant"], agent: ["jett"] });
    const names = tileNames();
    expect(names.length).toBeGreaterThan(0);
    for (const n of names) expect(h.mock.state.clips.find((c) => c.name === n)?.tags.agent).toContain("jett");
    expect(within(picker).getByRole("button", { name: /^Jett/ }).getAttribute("aria-pressed")).toBe("true");
  });

  test("debounced search sends the text once typing pauses", async () => {
    const h = await boot();
    await renderUi(<LibraryView />);
    h.clearCalls();
    const box = screen.getByRole("searchbox", { name: "Search clips" });
    fireEvent.change(box, { target: { value: "bru" } });
    fireEvent.change(box, { target: { value: "bruh" } });
    expect(h.calls("query_clips").length).toBe(0);
    await waitFor(() => expect(h.calls("query_clips").some((c) => c.query.text === "bruh")).toBe(true));
    expect(h.calls("query_clips").some((c) => c.query.text === "bru")).toBe(false);
    await settle();
    expect(tileNames().some((n) => /bruh/i.test(n))).toBe(true);
  });
});

describe("tiles", () => {
  test("pointerdown plays and pointerup releases the clip", async () => {
    const h = await boot();
    await renderUi(<LibraryView />);
    const first = screen.getByRole("grid", { name: "Clips" }).querySelector<HTMLButtonElement>(".tile-main");
    if (!first) throw new Error("no tile rendered");
    const clipId = first.dataset.clipId!;
    h.clearCalls();

    await actAsync(() => fireEvent.pointerDown(first, { button: 0, pointerId: 1 }));
    expect(h.calls("play_clip")).toEqual([{ clipId }]);
    expect(h.calls("release_clip")).toEqual([]);

    await actAsync(() => fireEvent.pointerUp(first, { button: 0, pointerId: 1 }));
    expect(h.calls("release_clip")).toEqual([{ clipId }]);

    // A second pointerup without a press does nothing.
    await actAsync(() => fireEvent.pointerUp(first, { button: 0, pointerId: 1 }));
    expect(h.calls("release_clip").length).toBe(1);
  });

  test("right/middle buttons don't play; Ctrl+click toggles selection and shows the bulk bar", async () => {
    const h = await boot();
    await renderUi(<LibraryView />);
    const tiles = screen.getByRole("grid", { name: "Clips" }).querySelectorAll<HTMLButtonElement>(".tile-main");
    h.clearCalls();
    await actAsync(() => fireEvent.pointerDown(tiles[0]!, { button: 1 }));
    await actAsync(() => fireEvent.pointerDown(tiles[0]!, { button: 0, ctrlKey: true }));
    await actAsync(() => fireEvent.pointerDown(tiles[1]!, { button: 0, ctrlKey: true }));
    expect(h.calls("play_clip")).toEqual([]);
    expect(useLibrary.getState().selected).toEqual([tiles[0]!.dataset.clipId!, tiles[1]!.dataset.clipId!]);
    expect(screen.getByText(/2 clips selected/)).toBeTruthy();
  });

  test("keyboard Space plays on keydown and releases on keyup", async () => {
    const h = await boot();
    await renderUi(<LibraryView />);
    const tile = screen.getByRole("grid", { name: "Clips" }).querySelector<HTMLButtonElement>(".tile-main")!;
    h.clearCalls();
    await actAsync(() => fireEvent.keyDown(tile, { key: " ", code: "Space" }));
    await actAsync(() => fireEvent.keyUp(tile, { key: " ", code: "Space" }));
    expect(h.calls("play_clip").length).toBe(1);
    expect(h.calls("release_clip").length).toBe(1);
  });

  test("grid columns fit the width", () => {
    expect(gridColumns(0, 112)).toBe(1);
    expect(gridColumns(122 * 4 - 10, 112)).toBe(4);
    expect(gridColumns(1000, 40)).toBe(Math.floor(1010 / 74));
  });
});
