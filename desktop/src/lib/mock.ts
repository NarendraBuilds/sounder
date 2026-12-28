/**
 * In-memory mock of the Rust core for browser development and tests.
 * STUB: the UI implementer fills this in so every command in `Commands` behaves plausibly
 * (seeded library of fake clips with tags across all facets, presets, profiles, a fake deck, meters).
 */
import type { Backend } from "./api";

export function createMockBackend(): Backend {
  return {
    async invoke(cmd) {
      throw new Error(`mock: ${String(cmd)} not implemented`);
    },
    async listen() {
      return () => {};
    },
  };
}
