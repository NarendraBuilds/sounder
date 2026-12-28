/** Settings save helpers: immediate saves for switches/selects, debounced saves for sliders. */
import { useCallback, useEffect, useRef } from "react";
import type { Settings } from "../../bindings";
import { useApp } from "../../store/app";

/** Debounce for slider-driven settings saves, ms. */
export const SETTINGS_DEBOUNCE_MS = 300;

/** A settings edit. */
export type Mutate = (draft: Settings) => void;

/** Save helpers bound to the app store. */
export interface SettingsSaver {
  /** Save now. */
  save(mutate: Mutate): Promise<boolean>;
  /** Save after the debounce; later edits with the same `key` replace earlier ones. */
  later(key: string, mutate: Mutate): void;
  /** Save pending debounced edits now. */
  flush(): void;
}

/** Settings saver; pending debounced edits are flushed on unmount so nothing is lost. */
export function useSettingsSaver(ms = SETTINGS_DEBOUNCE_MS): SettingsSaver {
  const pending = useRef(new Map<string, Mutate>());
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  /** Take the pending edits (and cancel the timer). */
  const take = useCallback((): Mutate[] => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    const edits = [...pending.current.values()];
    pending.current.clear();
    return edits;
  }, []);

  const flush = useCallback(() => {
    const edits = take();
    if (edits.length) void useApp.getState().updateSettings((d) => edits.forEach((m) => m(d)));
  }, [take]);

  useEffect(() => flush, [flush]);

  // Pending slider edits ride along so the immediate save doesn't race them.
  const save = useCallback(
    (mutate: Mutate) => {
      const edits = take();
      return useApp.getState().updateSettings((d) => {
        edits.forEach((m) => m(d));
        mutate(d);
      });
    },
    [take],
  );

  const later = useCallback(
    (key: string, mutate: Mutate) => {
      pending.current.set(key, mutate);
      if (timer.current) clearTimeout(timer.current);
      timer.current = setTimeout(flush, ms);
    },
    [flush, ms],
  );

  return { save, later, flush };
}
