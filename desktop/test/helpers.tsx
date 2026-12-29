/** Shared UI test harness: a fresh, timer-free mock backend wired into the stores. */
import { act, cleanup, render, type RenderResult } from "@testing-library/react";
import type { ReactElement } from "react";
import type { CommandName, Commands } from "../src/lib/api";
import { setBackendForTests } from "../src/lib/api";
import { createMockBackend, type MockBackend, type MockOptions } from "../src/lib/mock";
import { loadInitial, setLibraryRefreshGap, subscribeAll } from "../src/store/events";
import { resetAllStores } from "../src/store/reset";

/** A booted mock plus helpers to inspect the commands the UI sent. */
export interface Harness {
  mock: MockBackend;
  /** Arguments of every call to `cmd`, in order. */
  calls<K extends CommandName>(cmd: K): Commands[K]["args"][];
  /** Forget recorded calls (e.g. after boot). */
  clearCalls(): void;
  dispose(): void;
}

let current: Harness | null = null;

/** Options every UI test starts from: no persistence, meters, delays or auto-pairing. */
export const TEST_MOCK_OPTIONS: MockOptions = {
  persist: false,
  meters: false,
  delayScale: 0,
  autoPairAfterMs: null,
  foregroundProfileId: "pr_default",
  onboardingComplete: true,
};

/** Reset the stores, install a fresh mock, subscribe to events and load the initial state. */
export async function boot(options: MockOptions = {}): Promise<Harness> {
  current?.dispose();
  resetAllStores();
  // Library refetches run on every change (no coalescing gap), so tests can settle with no waits.
  setLibraryRefreshGap(0);
  const mock = createMockBackend({ ...TEST_MOCK_OPTIONS, ...options });
  setBackendForTests(mock);
  let off: (() => void) | null = null;
  await act(async () => {
    off = await subscribeAll();
    await loadInitial();
  });
  const harness: Harness = {
    mock,
    calls: <K extends CommandName>(cmd: K) => mock.calls.filter((c) => c.cmd === cmd).map((c) => c.args as Commands[K]["args"]),
    clearCalls: () => {
      mock.calls.length = 0;
    },
    dispose: () => {
      cleanup();
      off?.();
      mock.dispose();
      // Keep the (disposed) mock installed so late effects never spin up a default, persisting mock.
      if (current === harness) current = null;
    },
  };
  current = harness;
  return harness;
}

/** Dispose the harness created by the last {@link boot}. */
export function shutdown(): void {
  current?.dispose();
  current = null;
}

/** Render inside `act` and let mount effects (and their first backend round-trips) settle. */
export async function renderUi(ui: ReactElement): Promise<RenderResult> {
  let result: RenderResult | null = null;
  await act(async () => {
    result = render(ui);
    await sleep(0);
  });
  return result!;
}

/** Plain timer sleep. */
export function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/** Advance real time inside `act` so debounced work and resulting renders complete. */
export async function settle(ms = 0): Promise<void> {
  await act(async () => {
    await sleep(ms);
  });
  await act(async () => {
    await sleep(0);
  });
}

/** Run a UI interaction inside `act` and let resulting promises settle. */
export async function actAsync(fn: () => unknown): Promise<void> {
  await act(async () => {
    await fn();
    await sleep(0);
  });
}
