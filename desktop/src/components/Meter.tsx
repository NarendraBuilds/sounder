/** Level meter bar (dBFS) with an optional peak tick and threshold marker. */
import { dbToFraction, formatDb } from "../lib/format";

/** Props for {@link Meter}. */
export interface MeterProps {
  label: string;
  db: number;
  peakDb?: number;
  /** Marker (e.g. VAD threshold), dBFS. */
  markerDb?: number;
  floorDb?: number;
  compact?: boolean;
  /** Draw as gain reduction (0..maxDb, orange). */
  reduction?: boolean;
  maxDb?: number;
}

/** Horizontal meter. Exposed as `role="meter"` for assistive tech. */
export function Meter({ label, db, peakDb, markerDb, floorDb = -60, compact, reduction, maxDb = 12 }: MeterProps) {
  const frac = reduction ? Math.max(0, Math.min(1, db / maxDb)) : dbToFraction(db, floorDb);
  const hot = !reduction && db > -6;
  const warm = !reduction && db > -18;
  const display = reduction ? `${db.toFixed(1)} dB` : db <= -119 ? "-∞" : formatDb(db);
  return (
    <div
      className={`meter${compact ? " meter-compact" : ""}${reduction ? " meter-reduction" : ""}`}
      role="meter"
      aria-label={label}
      aria-valuemin={reduction ? 0 : floorDb}
      aria-valuemax={reduction ? maxDb : 0}
      aria-valuenow={Math.round((reduction ? db : Math.max(floorDb, db)) * 10) / 10}
      aria-valuetext={display}
      title={`${label}: ${display}`}
    >
      <div className={`meter-fill${hot ? " hot" : warm ? " warm" : ""}`} style={{ width: `${frac * 100}%` }} />
      {peakDb !== undefined && <div className="meter-peak" style={{ left: `${dbToFraction(peakDb, floorDb) * 100}%` }} />}
      {markerDb !== undefined && <div className="meter-marker" style={{ left: `${dbToFraction(markerDb, floorDb) * 100}%` }} />}
    </div>
  );
}
