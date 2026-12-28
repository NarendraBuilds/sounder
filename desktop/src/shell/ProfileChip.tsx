/** Active game profile chip: shows auto/pinned and lets the user pin a profile or return to auto-detect. */
import { useRef } from "react";
import { ContextMenu, type MenuItem } from "../components/ContextMenu";
import { Icon } from "../components/Icon";
import { useAnchoredMenu } from "../hooks/dom";
import { pinProfile } from "../store/actions";
import { useApp } from "../store/app";
import { useData } from "../store/data";

/** Active profile button with a menu to pin a profile or return to auto-detect. */
export function ProfileChip() {
  const state = useApp((s) => s.state);
  const profiles = useData((s) => s.profiles);
  const btn = useRef<HTMLButtonElement>(null);
  const menu = useAnchoredMenu();
  if (!state) return null;
  const active = profiles.find((p) => p.id === state.activeProfileId);
  const pinned = state.settings.ui.pinnedProfileId;
  const items: MenuItem[] = [
    { label: `${pinned === null ? "✓ " : ""}Auto-detect from game`, onSelect: () => void pinProfile(null) },
    ...profiles.map((p) => ({
      label: `${pinned === p.id ? "✓ " : ""}${p.emoji} ${p.name}`,
      hint: p.competitive ? "competitive" : undefined,
      onSelect: () => void pinProfile(p.id),
    })),
  ];
  return (
    <>
      <button
        ref={btn}
        type="button"
        className="chip-btn profile-chip"
        aria-haspopup="menu"
        aria-expanded={menu.pos !== null}
        aria-label={`Game profile: ${active?.name ?? state.activeProfileId} (${state.profileAuto ? "auto-detected" : "pinned"})`}
        title={state.profileAuto ? "Detected from the foreground app. Click to pin a profile." : "Pinned profile. Click to change or return to auto-detect."}
        onClick={() => menu.toggle(btn.current)}
      >
        <span aria-hidden="true">{active?.emoji ?? "🎮"}</span>
        <span className="profile-name">{active?.name ?? state.activeProfileId}</span>
        <span className={`badge ${state.profileAuto ? "badge-neutral" : "badge-accent"}`}>{state.profileAuto ? "Auto" : "Pinned"}</span>
        {active?.competitive && (
          <span className="badge badge-warn" title="Competitive profile: misleading clips hidden, auto-press PTT disabled">
            Comp
          </span>
        )}
        <Icon name="chevronDown" size={14} />
      </button>
      {menu.pos && <ContextMenu label="Game profile" x={menu.pos.x} y={menu.pos.y} items={items} onClose={menu.close} />}
    </>
  );
}
