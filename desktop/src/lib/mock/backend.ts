/** Assembles the mock backend: one `MockState` plus every command handler. */
import type { Backend, CommandName, Commands, EventName, Events } from "../api";
import { appHandlers } from "./handlers-app";
import { deckHandlers } from "./handlers-deck";
import { exploreHandlers } from "./handlers-explore";
import { hotkeyHandlers } from "./handlers-hotkeys";
import { libraryHandlers } from "./handlers-library";
import { playbackHandlers, startMeters } from "./handlers-playback";
import { sampleUpdate, updateHandlers } from "./handlers-updates";
import { voiceLineHandlers } from "./handlers-voice-lines";
import { MockState, type MockOptions } from "./state";
import type { Handler, Handlers } from "./types";

/** The mock backend with test hooks. */
export interface MockBackend extends Backend {
  /** Direct access to the mock's state (tests). */
  readonly state: MockState;
  /** Every command invoked so far, in order (tests). */
  readonly calls: { cmd: string; args: unknown }[];
  /** Emit an event as if the core did (tests / demos). */
  emit<E extends EventName>(event: E, payload: Events[E]): void;
  /** Stop all timers and drop listeners. */
  dispose(): void;
}

function errorMessage(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return String(e);
}

/**
 * Browser defaults: `?fresh` resets persisted settings, `?nocable` simulates a missing VB-Cable,
 * `?onboarding` forces the wizard, `?update` offers a newer release.
 */
function browserDefaults(): MockOptions {
  if (typeof window === "undefined" || typeof location === "undefined") return {};
  try {
    const params = new URLSearchParams(location.search);
    const opts: MockOptions = {};
    if (params.has("fresh")) localStorage.removeItem("sounder.mock.settings.v1");
    if (params.has("nocable")) opts.virtualCableInstalled = false;
    if (params.has("onboarding")) opts.onboardingComplete = false;
    if (params.has("update")) opts.availableUpdate = sampleUpdate();
    return opts;
  } catch {
    return {};
  }
}

/** Create a fully working in-memory backend (used outside Tauri and in tests). */
export function createMockBackend(options?: MockOptions): MockBackend {
  const state = new MockState(options ?? browserDefaults());
  const handlers: Handlers = {
    ...appHandlers(state),
    ...libraryHandlers(state),
    ...playbackHandlers(state),
    ...hotkeyHandlers(state),
    ...deckHandlers(state),
    ...exploreHandlers(state),
    ...voiceLineHandlers(state),
    ...updateHandlers(state),
  };
  if (state.opts.meters) startMeters(state);

  return {
    state,
    calls: state.calls,
    async invoke<K extends CommandName>(cmd: K, args: Commands[K]["args"]): Promise<Commands[K]["result"]> {
      state.calls.push({ cmd, args: structuredClone(args) });
      const handler = handlers[cmd] as Handler<K> | undefined;
      if (!handler) throw `Unknown command: ${String(cmd)}`;
      try {
        const result = await handler(structuredClone(args));
        return result === undefined ? (null as Commands[K]["result"]) : structuredClone(result);
      } catch (e) {
        // Tauri rejects with the error string, so the mock does too.
        throw errorMessage(e);
      }
    },
    async listen<E extends EventName>(event: E, handler: (payload: Events[E]) => void): Promise<() => void> {
      return state.listen(event, handler);
    },
    emit: (event, payload) => state.emit(event, payload),
    dispose: () => state.dispose(),
  };
}
