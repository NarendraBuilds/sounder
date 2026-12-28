/**
 * Source waveform (from `get_waveform`) with draggable trim handles. Handles are ARIA sliders:
 * arrows move 10 ms (Shift: 100 ms), PageUp/PageDown 1 s, Home/End jump to the limits.
 */
import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import { api } from "../../lib/api";
import { formatDuration } from "../../lib/format";
import { run } from "../../store/run";
import { useClipVoice } from "../../store/live";

/** Shortest allowed trimmed span, ms. */
export const MIN_TRIM_SPAN_MS = 50;

/** Waveform resolution requested from the core. */
export const WAVEFORM_BUCKETS = 480;

/** A trim range in source milliseconds (`endMs: null` = end of file). */
export interface Trim {
  startMs: number;
  endMs: number | null;
}

/**
 * Clamp a trim so `0 <= start < end <= duration` with at least {@link MIN_TRIM_SPAN_MS} between
 * them. An end at (or past) the file end becomes `null`.
 */
export function clampTrim(startMs: number, endMs: number | null, durationMs: number, moved: "start" | "end" = "start"): Trim {
  const dur = Math.max(MIN_TRIM_SPAN_MS, Math.round(durationMs));
  let start = Math.round(Math.max(0, Math.min(startMs, dur - MIN_TRIM_SPAN_MS)));
  let end = Math.round(Math.max(MIN_TRIM_SPAN_MS, Math.min(endMs ?? dur, dur)));
  if (end - start < MIN_TRIM_SPAN_MS) {
    if (moved === "start") start = end - MIN_TRIM_SPAN_MS;
    else end = start + MIN_TRIM_SPAN_MS;
  }
  return { startMs: Math.max(0, start), endMs: end >= dur ? null : end };
}

/** Load waveform peaks for a clip (empty while loading or on failure). */
function usePeaks(clipId: string): number[] {
  const [peaks, setPeaks] = useState<number[]>([]);
  useEffect(() => {
    let live = true;
    setPeaks([]);
    void run(api.getWaveform(clipId, WAVEFORM_BUCKETS), { silent: true }).then((p) => {
      if (live && p) setPeaks(p);
    });
    return () => {
      live = false;
    };
  }, [clipId]);
  return peaks;
}

function draw(canvas: HTMLCanvasElement, peaks: readonly number[], color: string) {
  const ctx = canvas.getContext?.("2d");
  if (!ctx) return;
  const ratio = window.devicePixelRatio || 1;
  const w = canvas.clientWidth || 600;
  const h = canvas.clientHeight || 96;
  canvas.width = Math.round(w * ratio);
  canvas.height = Math.round(h * ratio);
  ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
  ctx.clearRect(0, 0, w, h);
  if (peaks.length === 0) return;
  ctx.fillStyle = color;
  const bar = w / peaks.length;
  const mid = h / 2;
  for (let i = 0; i < peaks.length; i++) {
    const v = Math.max(0.02, Math.min(1, peaks[i] ?? 0));
    const ph = v * (h - 4);
    ctx.fillRect(i * bar, mid - ph / 2, Math.max(1, bar - 0.5), ph);
  }
}

/** Props for {@link Waveform}. */
export interface WaveformProps {
  clipId: string;
  sourceDurationMs: number;
  trim: Trim;
  fadeInMs: number;
  fadeOutMs: number;
  color: string;
  onChange(trim: Trim): void;
}

/** Waveform with draggable trim and fade handles (keyboard adjustable). */
export function Waveform({ clipId, sourceDurationMs, trim, fadeInMs, fadeOutMs, color, onChange }: WaveformProps) {
  const peaks = usePeaks(clipId);
  const canvas = useRef<HTMLCanvasElement>(null);
  const track = useRef<HTMLDivElement>(null);
  const drag = useRef<"start" | "end" | null>(null);
  const voice = useClipVoice(clipId);
  const dur = Math.max(1, sourceDurationMs);
  const end = trim.endMs ?? dur;
  const pct = (ms: number) => `${(Math.max(0, Math.min(dur, ms)) / dur) * 100}%`;

  useEffect(() => {
    const c = canvas.current;
    if (!c) return;
    draw(c, peaks, color);
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => draw(c, peaks, color));
    ro.observe(c);
    return () => ro.disconnect();
  }, [peaks, color]);

  const msAt = (clientX: number) => {
    const r = track.current?.getBoundingClientRect();
    if (!r || r.width <= 0) return 0;
    return ((clientX - r.left) / r.width) * dur;
  };

  const set = (which: "start" | "end", ms: number) => {
    onChange(which === "start" ? clampTrim(ms, trim.endMs, dur, "start") : clampTrim(trim.startMs, ms, dur, "end"));
  };

  const onKey = (which: "start" | "end") => (e: KeyboardEvent<HTMLDivElement>) => {
    const cur = which === "start" ? trim.startMs : end;
    const small = e.shiftKey ? 100 : 10;
    let next: number;
    switch (e.key) {
      case "ArrowLeft":
      case "ArrowDown":
        next = cur - small;
        break;
      case "ArrowRight":
      case "ArrowUp":
        next = cur + small;
        break;
      case "PageDown":
        next = cur - 1000;
        break;
      case "PageUp":
        next = cur + 1000;
        break;
      case "Home":
        next = which === "start" ? 0 : trim.startMs + MIN_TRIM_SPAN_MS;
        break;
      case "End":
        next = which === "start" ? end - MIN_TRIM_SPAN_MS : dur;
        break;
      default:
        return;
    }
    e.preventDefault();
    set(which, next);
  };

  const onHandleDown = (which: "start" | "end") => (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    drag.current = which;
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // Synthetic events (tests) have no active pointer.
    }
    e.currentTarget.focus();
  };

  const onMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (drag.current) set(drag.current, msAt(e.clientX));
  };
  const onUp = () => {
    drag.current = null;
  };

  /** Click on the track moves the nearer handle there. */
  const onTrackDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || drag.current) return;
    const ms = msAt(e.clientX);
    set(Math.abs(ms - trim.startMs) <= Math.abs(ms - end) ? "start" : "end", ms);
  };

  const playhead = voice && voice.durMs > 0 ? trim.startMs + (end - trim.startMs) * Math.min(1, voice.posMs / voice.durMs) : null;
  const fadeIn = Math.min(fadeInMs, end - trim.startMs);
  const fadeOut = Math.min(fadeOutMs, end - trim.startMs);

  return (
    <div className="waveform">
      <div ref={track} className="wave-track" onPointerDown={onTrackDown} onPointerMove={onMove} onPointerUp={onUp} onPointerCancel={onUp}>
        <canvas ref={canvas} className="wave-canvas" aria-hidden="true" />
        {peaks.length === 0 && <span className="wave-loading">Loading waveform…</span>}
        <div className="wave-cut" style={{ left: 0, width: pct(trim.startMs) }} />
        <div className="wave-cut" style={{ left: pct(end), right: 0 }} />
        {fadeIn > 0 && <div className="wave-fade in" style={{ left: pct(trim.startMs), width: `${(fadeIn / dur) * 100}%` }} />}
        {fadeOut > 0 && <div className="wave-fade out" style={{ left: pct(end - fadeOut), width: `${(fadeOut / dur) * 100}%` }} />}
        {playhead !== null && <div className="wave-playhead" style={{ left: pct(playhead) }} />}
        <div
          className="wave-handle start"
          role="slider"
          tabIndex={0}
          aria-label="Trim start"
          aria-valuemin={0}
          aria-valuemax={Math.round(end - MIN_TRIM_SPAN_MS)}
          aria-valuenow={trim.startMs}
          aria-valuetext={formatDuration(trim.startMs)}
          style={{ left: pct(trim.startMs) }}
          onPointerDown={onHandleDown("start")}
          onKeyDown={onKey("start")}
        />
        <div
          className="wave-handle end"
          role="slider"
          tabIndex={0}
          aria-label="Trim end"
          aria-valuemin={Math.round(trim.startMs + MIN_TRIM_SPAN_MS)}
          aria-valuemax={dur}
          aria-valuenow={end}
          aria-valuetext={formatDuration(end)}
          style={{ left: pct(end) }}
          onPointerDown={onHandleDown("end")}
          onKeyDown={onKey("end")}
        />
      </div>
      <div className="wave-legend">
        <span>Start {formatDuration(trim.startMs)}</span>
        <span>Length {formatDuration(end - trim.startMs)}</span>
        <span>End {formatDuration(end)}</span>
        {(trim.startMs > 0 || trim.endMs !== null) && (
          <button type="button" className="link-btn" onClick={() => onChange({ startMs: 0, endMs: null })}>
            Reset trim
          </button>
        )}
      </div>
    </div>
  );
}
