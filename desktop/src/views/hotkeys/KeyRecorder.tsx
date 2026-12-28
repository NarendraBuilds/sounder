/**
 * Records a global shortcut: press keys (KeyboardEvent.code → accelerator) or the side mouse
 * buttons (3/4 → Mouse4/Mouse5). Sounder's own global shortcuts are suspended while recording so
 * the pressed combination isn't swallowed by an existing binding.
 */
import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { buildAccelerator, eventModifiers, formatAccelerator, isModifierCode, keyEventToAccelerator, mouseButtonToAccelerator, type KeyLike } from "../../lib/accelerator";
import { api } from "../../lib/api";
import { run } from "../../store/run";

/** What a key press means while recording. */
export type RecorderAction = { kind: "set"; accelerator: string } | { kind: "pending"; preview: string } | { kind: "cancel" } | { kind: "clear" };

/**
 * Interpret a keydown while recording: bare Escape cancels, bare Backspace/Delete clears,
 * modifiers alone keep recording (with a preview), anything else completes the accelerator.
 */
export function recorderAction(e: KeyLike): RecorderAction {
  const mods = eventModifiers(e);
  if (mods.length === 0 && e.code === "Escape") return { kind: "cancel" };
  if (mods.length === 0 && (e.code === "Backspace" || e.code === "Delete")) return { kind: "clear" };
  if (isModifierCode(e.code)) return { kind: "pending", preview: mods.length ? formatAccelerator(buildAccelerator(mods, "A")).replace(/A$/, "…") : "…" };
  const acc = keyEventToAccelerator(e);
  return acc ? { kind: "set", accelerator: acc } : { kind: "pending", preview: "…" };
}

/** Suspend/resume Sounder's global shortcuts (reference counted across recorders). */
let suspendCount = 0;
function suspend(on: boolean) {
  suspendCount = Math.max(0, suspendCount + (on ? 1 : -1));
  if ((on && suspendCount === 1) || (!on && suspendCount === 0)) void run(api.setHotkeysSuspended(on), { silent: true });
}

/** Props for {@link KeyRecorder}. */
export interface KeyRecorderProps {
  /** Accessible name, e.g. "Shortcut". */
  label: string;
  value: string;
  onChange(accelerator: string): void;
  /** Accept Mouse4/Mouse5 (default true). */
  allowMouse?: boolean;
  placeholder?: string;
}

/** Button that records a key combination or mouse side button (hotkeys are suspended while recording). */
export function KeyRecorder({ label, value, onChange, allowMouse = true, placeholder = "Not set" }: KeyRecorderProps) {
  const [recording, setRecording] = useState(false);
  const [preview, setPreview] = useState("");
  const btn = useRef<HTMLButtonElement>(null);
  const active = useRef(false);

  const start = () => {
    if (active.current) return;
    active.current = true;
    suspend(true);
    setPreview("");
    setRecording(true);
  };
  const stop = () => {
    if (!active.current) return;
    active.current = false;
    suspend(false);
    setRecording(false);
    setPreview("");
  };

  useEffect(() => () => stop(), []);

  const onKeyDown = (e: ReactKeyboardEvent<HTMLButtonElement>) => {
    if (!recording) {
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        start();
      }
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    const a = recorderAction(e);
    if (a.kind === "pending") setPreview(a.preview);
    else {
      if (a.kind === "set") onChange(a.accelerator);
      if (a.kind === "clear") onChange("");
      stop();
    }
  };

  return (
    <span className={`key-recorder${recording ? " recording" : ""}`}>
      <button
        ref={btn}
        type="button"
        className="kbd-btn"
        aria-label={`${label}: ${recording ? "press a key combination, Escape to cancel" : value ? formatAccelerator(value) : placeholder}`}
        aria-live="polite"
        onClick={() => (recording ? undefined : start())}
        onKeyDown={onKeyDown}
        onBlur={stop}
        onMouseDown={(e) => {
          if (!recording || !allowMouse) return;
          const acc = mouseButtonToAccelerator(e.button);
          if (acc) {
            e.preventDefault();
            onChange(acc);
            stop();
          }
        }}
        onAuxClick={(e) => e.preventDefault()}
        onContextMenu={(e) => recording && e.preventDefault()}
      >
        {recording ? <span className="rec">● {preview || "Press keys…"}</span> : value ? <kbd>{formatAccelerator(value)}</kbd> : <span className="muted">{placeholder}</span>}
      </button>
      {value && !recording && (
        <button type="button" className="link-btn" aria-label={`Clear ${label}`} onClick={() => onChange("")}>
          Clear
        </button>
      )}
    </span>
  );
}
