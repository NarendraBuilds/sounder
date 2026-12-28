/** DOM hooks: element size, outside clicks, focus trapping. */
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";

/** Menu position anchored under a button; ignores the click that follows an outside-dismiss on the same button. */
export function useAnchoredMenu(): {
  pos: { x: number; y: number } | null;
  toggle(anchor: HTMLElement | null): void;
  openAt(x: number, y: number): void;
  close(): void;
} {
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);
  const closedAt = useRef(0);
  const toggle = useCallback((anchor: HTMLElement | null) => {
    if (performance.now() - closedAt.current < 250) return;
    setPos((cur) => {
      if (cur) return null;
      const r = anchor?.getBoundingClientRect();
      return { x: r?.left ?? 0, y: (r?.bottom ?? 0) + 4 };
    });
  }, []);
  const openAt = useCallback((x: number, y: number) => setPos({ x, y }), []);
  const close = useCallback(() => {
    closedAt.current = performance.now();
    setPos(null);
  }, []);
  return { pos, toggle, openAt, close };
}

/** Observed content width of an element (falls back to the window width before layout / in tests). */
export function useElementWidth(ref: RefObject<HTMLElement | null>, fallback = 960): number {
  const [width, setWidth] = useState(fallback);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const read = () => {
      const w = el.clientWidth;
      setWidth(w > 0 ? w : typeof window !== "undefined" && window.innerWidth > 0 ? Math.min(window.innerWidth, fallback) : fallback);
    };
    read();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(read);
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref, fallback]);
  return width;
}

/** Call `onOutside` on pointerdown outside `ref` or on Escape. */
export function useDismiss(ref: RefObject<HTMLElement | null>, onOutside: () => void, active = true): void {
  useEffect(() => {
    if (!active) return;
    const down = (e: PointerEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onOutside();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") onOutside();
    };
    document.addEventListener("pointerdown", down, true);
    document.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("pointerdown", down, true);
      document.removeEventListener("keydown", key);
    };
  }, [ref, onOutside, active]);
}

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/** Keep Tab focus inside `ref` while mounted; restores focus to the previously focused element. */
export function useFocusTrap(ref: RefObject<HTMLElement | null>, active = true): void {
  useEffect(() => {
    if (!active) return;
    const el = ref.current;
    if (!el) return;
    const previous = document.activeElement as HTMLElement | null;
    const first = el.querySelector<HTMLElement>("[data-autofocus]") ?? el.querySelector<HTMLElement>(FOCUSABLE);
    (first ?? el).focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Tab") return;
      const items = Array.from(el.querySelectorAll<HTMLElement>(FOCUSABLE));
      if (items.length === 0) return;
      const firstItem = items[0]!;
      const lastItem = items[items.length - 1]!;
      if (e.shiftKey && document.activeElement === firstItem) {
        e.preventDefault();
        lastItem.focus();
      } else if (!e.shiftKey && document.activeElement === lastItem) {
        e.preventDefault();
        firstItem.focus();
      }
    };
    el.addEventListener("keydown", onKey);
    return () => {
      el.removeEventListener("keydown", onKey);
      if (previous && document.contains(previous)) previous.focus();
    };
  }, [ref, active]);
}
