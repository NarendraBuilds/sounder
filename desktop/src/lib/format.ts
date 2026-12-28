/** Small, pure formatting helpers shared by the UI. */

/** `1234` -> `"1.2s"`, `65000` -> `"1:05"`. */
export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return "0.0s";
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)}s`;
  const total = Math.round(ms / 1000);
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

/** `-3` -> `"-3.0 dB"`, `2` -> `"+2.0 dB"`. */
export function formatDb(db: number, digits = 1): string {
  if (!Number.isFinite(db)) return "-∞ dB";
  const sign = db > 0 ? "+" : "";
  return `${sign}${db.toFixed(digits)} dB`;
}

/** Signed number with unit, e.g. `formatSigned(4, " st")` -> `"+4 st"`. */
export function formatSigned(value: number, unit = "", digits = 0): string {
  const sign = value > 0 ? "+" : "";
  return `${sign}${value.toFixed(digits)}${unit}`;
}

/** Relative time like "3 min ago" from epoch ms. */
export function formatAgo(ts: number | null | undefined, now = Date.now()): string {
  if (ts == null) return "never";
  const diff = Math.max(0, now - ts);
  const sec = Math.round(diff / 1000);
  if (sec < 45) return "just now";
  const min = Math.round(sec / 60);
  if (min < 60) return `${min} min ago`;
  const h = Math.round(min / 60);
  if (h < 24) return `${h} h ago`;
  const d = Math.round(h / 24);
  if (d < 30) return `${d} d ago`;
  const mo = Math.round(d / 30);
  if (mo < 12) return `${mo} mo ago`;
  return `${Math.round(mo / 12)} y ago`;
}

/** Remaining time as `m:ss`, clamped at zero. */
export function formatCountdown(ms: number): string {
  const total = Math.max(0, Math.ceil(ms / 1000));
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

/** Hz with k suffix: `3400` -> `"3.4 kHz"`, `150` -> `"150 Hz"`. */
export function formatHz(hz: number): string {
  if (hz >= 1000) return `${(hz / 1000).toFixed(hz >= 10_000 ? 0 : 1)} kHz`;
  return `${Math.round(hz)} Hz`;
}

/** Clamp `v` into `[min, max]` (NaN becomes `min`). */
export function clamp(v: number, min: number, max: number): number {
  if (Number.isNaN(v)) return min;
  return Math.min(max, Math.max(min, v));
}

/** Map a dBFS level to a 0..1 meter fraction over `[floorDb, 0]`. */
export function dbToFraction(db: number, floorDb = -60): number {
  if (!Number.isFinite(db)) return 0;
  return clamp((db - floorDb) / -floorDb, 0, 1);
}

/** Title-case a slug: `"fail-sad"` -> `"Fail Sad"`. */
export function titleCase(slug: string): string {
  return slug
    .split(/[-_\s]+/)
    .filter(Boolean)
    .map((w) => w[0]!.toUpperCase() + w.slice(1))
    .join(" ");
}

/** Lower-kebab slug of free text (used for custom tag ids). */
export function slugify(text: string): string {
  return text
    .trim()
    .toLowerCase()
    .normalize("NFKD")
    .replace(/[̀-ͯ]/g, "")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
}

/** Plural helper: `plural(1, "clip")` -> `"1 clip"`. */
export function plural(n: number, word: string, pluralWord = `${word}s`): string {
  return `${n} ${n === 1 ? word : pluralWord}`;
}
