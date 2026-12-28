/** Toast queue (from `app://toast` and from failed commands). */
import { create } from "zustand";
import type { ToastLevel } from "../bindings";

/** One visible toast. */
export interface ToastItem {
  id: number;
  level: ToastLevel;
  message: string;
}

interface ToastStore {
  toasts: ToastItem[];
  push(level: ToastLevel, message: string): number;
  dismiss(id: number): void;
}

const MAX_TOASTS = 5;
let nextId = 1;
const timers = new Map<number, ReturnType<typeof setTimeout>>();

/** Initial toast store state. */
export const initialToasts = { toasts: [] as ToastItem[] };

/** Toast queue with auto-dismiss and de-duplication. */
export const useToasts = create<ToastStore>()((set, get) => ({
  ...initialToasts,
  push(level, message) {
    const text = message.trim() || "Something went wrong";
    const dup = get().toasts.find((t) => t.message === text && t.level === level);
    if (dup) return dup.id;
    const id = nextId++;
    set((s) => ({ toasts: [...s.toasts, { id, level, message: text }].slice(-MAX_TOASTS) }));
    const ttl = level === "error" ? 7000 : level === "warning" ? 5500 : 4000;
    timers.set(
      id,
      setTimeout(() => get().dismiss(id), ttl),
    );
    return id;
  },
  dismiss(id) {
    const t = timers.get(id);
    if (t) clearTimeout(t);
    timers.delete(id);
    set((s) => ({ toasts: s.toasts.filter((x) => x.id !== id) }));
  },
}));

/** Clear all toasts and their timers (tests). */
export function resetToasts(): void {
  for (const t of timers.values()) clearTimeout(t);
  timers.clear();
  useToasts.setState({ ...initialToasts });
}

/** Shorthand for pushing a toast from anywhere. */
export function toast(level: ToastLevel, message: string): void {
  useToasts.getState().push(level, message);
}
