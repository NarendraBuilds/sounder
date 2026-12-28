/** Toggleable filter chip with an optional count. */
import type { ReactNode } from "react";

/** Props for {@link Chip}. */
export interface ChipProps {
  label: ReactNode;
  selected: boolean;
  onToggle(): void;
  count?: number;
  emoji?: string | null;
  title?: string;
  disabled?: boolean;
  size?: "sm" | "md" | "lg";
}

/** A pressed/unpressed chip (`aria-pressed`). Zero-count unselected chips are dimmed but still usable. */
export function Chip({ label, selected, onToggle, count, emoji, title, disabled, size = "md" }: ChipProps) {
  const empty = count === 0 && !selected;
  return (
    <button
      type="button"
      className={`chip chip-${size}${selected ? " selected" : ""}${empty ? " empty" : ""}`}
      aria-pressed={selected}
      title={title}
      disabled={disabled}
      onClick={onToggle}
    >
      {emoji && (
        <span className="chip-emoji" aria-hidden="true">
          {emoji}
        </span>
      )}
      <span className="chip-label">{label}</span>
      {count !== undefined && <span className="chip-count">{count}</span>}
    </button>
  );
}
