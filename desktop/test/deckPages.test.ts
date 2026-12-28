import { describe, expect, test } from "bun:test";
import type { Collection, ValorantAgent } from "../src/bindings";
import { deckPageLabel, deckPageOptions } from "../src/lib/deckPages";
import { defaultStep } from "../src/lib/macro";

// Page ids must match `crates/sounder-library/src/deck.rs` (`fav`, `recent`, `col:<id>`, `agent:<id>`):
// macros and profiles store them, and the desktop resolves them against the library's page list.
describe("deck page ids", () => {
  const collection = { id: "k_1", name: "Hype", emoji: "🔥", onDeck: true } as Collection;
  const hidden = { id: "k_2", name: "Private", emoji: "🔒", onDeck: false } as Collection;
  const agent = { id: "jett", name: "Jett" } as ValorantAgent;

  test("use the library's id scheme", () => {
    const ids = deckPageOptions([collection, hidden], [agent], { favoritesPage: true, agentPages: true }).map((o) => o.id);
    expect(ids).toEqual(["fav", "recent", "col:k_1", "agent:jett"]);
  });

  test("respect the favorites/agent page settings", () => {
    const ids = deckPageOptions([collection], [agent], { favoritesPage: false, agentPages: false }).map((o) => o.id);
    expect(ids).toEqual(["recent", "col:k_1"]);
  });

  test("labels fall back to the raw id", () => {
    const options = deckPageOptions([collection], [], { favoritesPage: true, agentPages: false });
    expect(deckPageLabel(options, "col:k_1")).toBe("🔥 Hype");
    expect(deckPageLabel(options, "col:gone")).toBe("col:gone");
    expect(deckPageLabel(options, null)).toBe("None");
  });

  test("a new switch-page macro step defaults to favorites", () => {
    expect(defaultStep("switchDeckPage", {})).toEqual({ type: "switchDeckPage", pageId: "fav" });
  });
});
