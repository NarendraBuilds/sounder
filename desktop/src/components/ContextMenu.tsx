/** Keyboard-navigable context menu positioned at a point, with optional submenus rendered inline. */
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useDismiss } from "../hooks/dom";

/** One menu entry. */
export interface MenuItem {
  label: string;
  icon?: ReactNode;
  onSelect?(): void;
  disabled?: boolean;
  danger?: boolean;
  /** Nested entries (shown as an expandable group). */
  children?: MenuItem[];
  hint?: string;
}

/** Props for {@link ContextMenu}. */
export interface ContextMenuProps {
  x: number;
  y: number;
  items: (MenuItem | "separator")[];
  onClose(): void;
  label: string;
}

/** Floating menu; arrow keys move, Enter selects, Escape closes. */
export function ContextMenu({ x, y, items, onClose, label }: ContextMenuProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [pos, setPos] = useState({ left: x, top: y });
  useDismiss(ref, onClose);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const w = el.offsetWidth || 220;
    const h = el.offsetHeight || 300;
    const vw = window.innerWidth || 1280;
    const vh = window.innerHeight || 800;
    setPos({ left: Math.max(4, Math.min(x, vw - w - 8)), top: Math.max(4, Math.min(y, vh - h - 8)) });
  }, [x, y, open]);

  useEffect(() => {
    ref.current?.querySelector<HTMLElement>('[role="menuitem"]:not([disabled])')?.focus();
  }, []);

  const onKey = (e: React.KeyboardEvent) => {
    const nodes = Array.from(ref.current?.querySelectorAll<HTMLElement>('[role="menuitem"]:not([disabled])') ?? []);
    const i = nodes.indexOf(document.activeElement as HTMLElement);
    if (e.key === "ArrowDown") {
      e.preventDefault();
      nodes[(i + 1) % nodes.length]?.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      nodes[(i - 1 + nodes.length) % nodes.length]?.focus();
    } else if (e.key === "Home") {
      e.preventDefault();
      nodes[0]?.focus();
    } else if (e.key === "End") {
      e.preventDefault();
      nodes[nodes.length - 1]?.focus();
    }
  };

  const render = (list: (MenuItem | "separator")[], depth: number): ReactNode =>
    list.map((item, idx) => {
      if (item === "separator") return <div key={`sep-${depth}-${idx}`} role="separator" className="menu-sep" />;
      if (item.children) {
        const expanded = open === item.label;
        return (
          <div key={item.label} className="menu-group">
            <button
              type="button"
              role="menuitem"
              aria-haspopup="true"
              aria-expanded={expanded}
              disabled={item.disabled || item.children.length === 0}
              className="menu-item"
              onClick={() => setOpen(expanded ? null : item.label)}
              onKeyDown={(e) => {
                if (e.key === "ArrowRight") setOpen(item.label);
                if (e.key === "ArrowLeft") setOpen(null);
              }}
            >
              {item.icon && <span className="menu-icon">{item.icon}</span>}
              <span className="menu-label">{item.label}</span>
              <span className="menu-hint">{expanded ? "▾" : "▸"}</span>
            </button>
            {expanded && (
              <div role="group" aria-label={item.label} className="menu-sub">
                {render(item.children, depth + 1)}
              </div>
            )}
          </div>
        );
      }
      return (
        <button
          key={`${depth}-${item.label}`}
          type="button"
          role="menuitem"
          disabled={item.disabled}
          className={`menu-item${item.danger ? " danger" : ""}`}
          onClick={() => {
            onClose();
            item.onSelect?.();
          }}
        >
          {item.icon && <span className="menu-icon">{item.icon}</span>}
          <span className="menu-label">{item.label}</span>
          {item.hint && <span className="menu-hint">{item.hint}</span>}
        </button>
      );
    });

  return (
    <div ref={ref} role="menu" aria-label={label} className="menu card" style={{ left: pos.left, top: pos.top }} onKeyDown={onKey}>
      {render(items, 0)}
    </div>
  );
}
