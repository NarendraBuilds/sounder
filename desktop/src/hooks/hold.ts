/** Press-and-hold gestures (PTT button, A/B compare, hold-to-play tiles) for pointer and keyboard. */
import { useEffect, useRef, type KeyboardEvent, type PointerEvent } from "react";

/** Event props to spread on the holdable element. */
export interface HoldProps {
  onPointerDown(e: PointerEvent<HTMLElement>): void;
  onPointerUp(e: PointerEvent<HTMLElement>): void;
  onPointerCancel(e: PointerEvent<HTMLElement>): void;
  onKeyDown(e: KeyboardEvent<HTMLElement>): void;
  onKeyUp(e: KeyboardEvent<HTMLElement>): void;
  onBlur(): void;
}

/** Keep receiving pointer events after the pointer leaves the element (no-op where unsupported). */
export function capturePointer(e: PointerEvent<HTMLElement>): void {
  try {
    e.currentTarget.setPointerCapture?.(e.pointerId);
  } catch {
    // Synthetic pointers (tests, some pens) can't be captured; the release still arrives via pointerup.
  }
}

/**
 * `onStart` when pressed (primary pointer button, or Space/Enter without auto-repeat) and `onEnd`
 * when released, cancelled, blurred or unmounted while held.
 */
export function useHold(onStart: () => void, onEnd: () => void): HoldProps {
  const held = useRef(false);
  const end = useRef(onEnd);
  end.current = onEnd;
  const start = useRef(onStart);
  start.current = onStart;

  useEffect(
    () => () => {
      if (held.current) {
        held.current = false;
        end.current();
      }
    },
    [],
  );

  const down = () => {
    if (held.current) return;
    held.current = true;
    start.current();
  };
  const up = () => {
    if (!held.current) return;
    held.current = false;
    end.current();
  };

  return {
    onPointerDown(e) {
      if (e.button !== 0) return;
      capturePointer(e);
      down();
    },
    onPointerUp: up,
    onPointerCancel: up,
    onKeyDown(e) {
      if ((e.key === " " || e.key === "Enter") && !e.repeat) {
        e.preventDefault();
        down();
      }
    },
    onKeyUp(e) {
      if (e.key === " " || e.key === "Enter") {
        e.preventDefault();
        up();
      }
    },
    onBlur: up,
  };
}
