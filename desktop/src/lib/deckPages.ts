/**
 * Deck page ids as used by `MacroStep::SwitchDeckPage` and `Profile.deck_page_id`.
 *
 * Convention (UI side; must match the deck server's page list): `"favorites"`, `"recent"`,
 * a collection's own id for on-deck collections, and `"agent:<agentId>"` for agent pages.
 */
import type { Collection, ValorantAgent } from "../bindings";

/** A selectable deck page. */
export interface DeckPageOption {
  id: string;
  label: string;
}

/** Deck page id of the favorites page. */
export const FAVORITES_PAGE_ID = "favorites";
/** Deck page id of the recently played page. */
export const RECENT_PAGE_ID = "recent";

/** Page id of an agent page. */
export function agentPageId(agentId: string): string {
  return `agent:${agentId}`;
}

/** Pages the deck can show given the current collections/agents and deck settings. */
export function deckPageOptions(collections: readonly Collection[], agents: readonly ValorantAgent[], opts: { favoritesPage: boolean; agentPages: boolean }): DeckPageOption[] {
  const out: DeckPageOption[] = [];
  if (opts.favoritesPage) out.push({ id: FAVORITES_PAGE_ID, label: "⭐ Favorites" });
  out.push({ id: RECENT_PAGE_ID, label: "🕘 Recently played" });
  for (const c of collections) if (c.onDeck) out.push({ id: c.id, label: `${c.emoji} ${c.name}` });
  if (opts.agentPages) for (const a of agents) out.push({ id: agentPageId(a.id), label: `Agent: ${a.name}` });
  return out;
}

/** Label of a page id (falls back to the raw id). */
export function deckPageLabel(options: readonly DeckPageOption[], id: string | null | undefined): string {
  if (!id) return "None";
  return options.find((o) => o.id === id)?.label ?? id;
}
