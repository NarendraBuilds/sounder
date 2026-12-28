/** Explore data: the trending feed and source registry (cached for the session). */
import { create } from "zustand";
import type { ExploreFeed, SourceInfo } from "../bindings";
import { api } from "../lib/api";
import { run } from "./run";

interface ExploreStore {
  feed: ExploreFeed | null;
  loading: boolean;
  /** Fetch the feed (`refresh` bypasses the core's cache). */
  loadFeed(refresh?: boolean): Promise<void>;
}

/** Initial explore store state. */
export const initialExplore = { feed: null as ExploreFeed | null, loading: false };

/** Trending feed and source registry, cached for the session. */
export const useExplore = create<ExploreStore>()((set, get) => ({
  ...initialExplore,
  async loadFeed(refresh = false) {
    if (get().loading) return;
    set({ loading: true });
    const feed = await run(api.getExploreFeed(refresh), { errorPrefix: "Couldn't load Explore" });
    set(feed ? { feed, loading: false } : { loading: false });
  },
}));

/** Source registry entry by id. */
export function findSource(sources: readonly SourceInfo[] | undefined, id: string): SourceInfo | undefined {
  return sources?.find((s) => s.id === id);
}
