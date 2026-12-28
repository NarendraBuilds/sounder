/**
 * In-memory mock of the Rust core for browser development (`bun run dev`) and tests.
 *
 * Every command in `Commands` behaves plausibly: a seeded library of ~70 tagged clips, all 18
 * built-in presets, game profiles, hotkeys/macros with conflict detection, collections, a fake
 * deck with QR pairing, animated meters, playback progress events, the Explore feed, Freesound,
 * URL inspection/import with progress, and tool status. See `./mock/` for the implementation.
 */
export { createMockBackend, type MockBackend } from "./mock/backend";
export { MockState, type MockOptions } from "./mock/state";
