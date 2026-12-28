/**
 * A soundboard tile (grid) and row (list). Press = `play_clip`, release = `release_clip` (hold-to-play
 * clips stop on release); Ctrl/⌘-click toggles selection, Shift-click selects a range.
 */
import { memo, useRef, type KeyboardEvent, type PointerEvent } from "react";
import type { Clip } from "../../bindings";
import { Icon } from "../../components/Icon";
import { capturePointer } from "../../hooks/hold";
import { formatAgo, formatDuration } from "../../lib/format";
import { playClip, releaseClip } from "../../store/actions";
import { useLibrary } from "../../store/library";
import { useClipVoice } from "../../store/live";
import { deleteClips, toggleFavorite } from "./clipActions";

/** Props shared by tiles and rows. */
export interface ClipItemProps {
  clip: Clip;
  index: number;
  selected: boolean;
  hotkeyLabel: string | undefined;
  /** Open the context menu at a viewport point. */
  onMenu(clip: Clip, x: number, y: number): void;
}

/** Pointer/keyboard play handlers for a clip's main surface. */
function usePlaySurface(clip: Clip, onMenu: ClipItemProps["onMenu"]) {
  const pressed = useRef(false);
  const start = () => {
    pressed.current = true;
    const lib = useLibrary.getState();
    if (lib.selected.length) lib.clearSelection();
    useLibrary.setState({ anchor: clip.id });
    void playClip(clip.id, clip.name);
  };
  const end = () => {
    if (!pressed.current) return;
    pressed.current = false;
    void releaseClip(clip.id);
  };
  return {
    onPointerDown(e: PointerEvent<HTMLElement>) {
      if (e.button !== 0) return;
      if (e.ctrlKey || e.metaKey) {
        useLibrary.getState().select(clip.id, "toggle");
        return;
      }
      if (e.shiftKey) {
        useLibrary.getState().select(clip.id, "range");
        return;
      }
      capturePointer(e);
      start();
    },
    onPointerUp: end,
    onPointerCancel: end,
    onBlur: end,
    onContextMenu(e: React.MouseEvent<HTMLElement>) {
      e.preventDefault();
      onMenu(clip, e.clientX, e.clientY);
    },
    onKeyDown(e: KeyboardEvent<HTMLElement>) {
      if ((e.key === " " || e.key === "Enter") && !e.repeat && !e.ctrlKey) {
        e.preventDefault();
        if (e.shiftKey) useLibrary.getState().select(clip.id, "toggle");
        else start();
      } else if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
        e.preventDefault();
        const r = e.currentTarget.getBoundingClientRect();
        onMenu(clip, r.left + 8, r.top + 8);
      } else if (e.key === "F2") {
        e.preventDefault();
        useLibrary.getState().openEditor(clip.id);
      } else if (e.key === "Delete") {
        e.preventDefault();
        void deleteClips([clip]);
      } else if ((e.key === "f" || e.key === "F") && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.preventDefault();
        void toggleFavorite(clip.id);
      }
    },
    onKeyUp(e: KeyboardEvent<HTMLElement>) {
      if (e.key === " " || e.key === "Enter") {
        e.preventDefault();
        end();
      }
    },
  };
}

function Progress({ clipId }: { clipId: string }) {
  const voice = useClipVoice(clipId);
  if (!voice) return null;
  const frac = voice.durMs > 0 ? Math.min(1, voice.posMs / voice.durMs) : 0;
  return (
    <span className="tile-progress" role="progressbar" aria-label="Playing" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(frac * 100)}>
      <span style={{ width: `${frac * 100}%` }} />
    </span>
  );
}

function FavButton({ clip }: { clip: Clip }) {
  return (
    <button
      type="button"
      className={`tile-fav${clip.isFavorite ? " on" : ""}`}
      aria-pressed={clip.isFavorite}
      aria-label={clip.isFavorite ? `Unfavorite ${clip.name}` : `Favorite ${clip.name}`}
      onPointerDown={(e) => e.stopPropagation()}
      onClick={() => void toggleFavorite(clip.id)}
    >
      <Icon name="star" size={14} filled={clip.isFavorite} />
    </button>
  );
}

function MoreButton({ clip, onMenu }: { clip: Clip; onMenu: ClipItemProps["onMenu"] }) {
  return (
    <button
      type="button"
      className="tile-more"
      aria-label={`More actions for ${clip.name}`}
      aria-haspopup="menu"
      onPointerDown={(e) => e.stopPropagation()}
      onClick={(e) => {
        const r = e.currentTarget.getBoundingClientRect();
        onMenu(clip, r.left, r.bottom + 4);
      }}
    >
      <Icon name="more" size={14} />
    </button>
  );
}

/** Flags shown as small badges. */
function flags(clip: Clip): string[] {
  const out: string[] = [];
  if (clip.settings.playbackMode === "holdToPlay") out.push("hold");
  if (clip.settings.playbackMode === "loop") out.push("loop");
  if (clip.settings.playbackMode === "playStop") out.push("toggle");
  if (clip.misleading) out.push("misleading");
  if (clip.contentRating === "explicit") out.push("explicit");
  if (clip.loudnessProfile !== "normal") out.push(clip.loudnessProfile === "earRape" ? "ear-rape" : "loud");
  return out;
}

/** Grid tile. */
export const ClipTile = memo(function ClipTile({ clip, index, selected, hotkeyLabel, onMenu }: ClipItemProps) {
  const surface = usePlaySurface(clip, onMenu);
  const f = flags(clip);
  return (
    <div className={`tile${selected ? " selected" : ""}`} role="gridcell" aria-selected={selected} data-index={index} style={{ ["--tile-color" as string]: clip.settings.color }}>
      <button
        type="button"
        className="tile-main"
        data-clip-id={clip.id}
        aria-label={`${clip.name}, ${formatDuration(clip.durationMs)}${hotkeyLabel ? `, hotkey ${hotkeyLabel}` : ""}`}
        aria-describedby={f.length ? `flags-${clip.id}` : undefined}
        {...surface}
      >
        <span className="tile-emoji" aria-hidden="true">
          {clip.settings.emoji}
        </span>
        <span className="tile-name">{clip.name}</span>
        <span className="tile-meta" aria-hidden="true">
          <span>{formatDuration(clip.durationMs)}</span>
          {hotkeyLabel && <kbd>{hotkeyLabel}</kbd>}
        </span>
        <Progress clipId={clip.id} />
      </button>
      {f.length > 0 && (
        <span className="tile-flags" id={`flags-${clip.id}`}>
          {f.map((x) => (
            <span key={x} className={`flag flag-${x}`}>
              {x}
            </span>
          ))}
        </span>
      )}
      <FavButton clip={clip} />
      <MoreButton clip={clip} onMenu={onMenu} />
    </div>
  );
});

/** List row. */
export const ClipRow = memo(function ClipRow({ clip, index, selected, hotkeyLabel, onMenu }: ClipItemProps) {
  const surface = usePlaySurface(clip, onMenu);
  const f = flags(clip);
  return (
    <div className={`clip-row${selected ? " selected" : ""}`} role="row" aria-rowindex={index + 1} aria-selected={selected} data-index={index} style={{ ["--tile-color" as string]: clip.settings.color }}>
      <div role="gridcell" className="row-main-cell">
        <button type="button" className="row-main" data-clip-id={clip.id} aria-label={`${clip.name}, ${formatDuration(clip.durationMs)}${hotkeyLabel ? `, hotkey ${hotkeyLabel}` : ""}`} {...surface}>
          <span className="row-emoji" aria-hidden="true">
            {clip.settings.emoji}
          </span>
          <span className="row-name">{clip.name}</span>
          <Progress clipId={clip.id} />
        </button>
      </div>
      <div role="gridcell" className="row-flags">
        {f.map((x) => (
          <span key={x} className={`flag flag-${x}`}>
            {x}
          </span>
        ))}
      </div>
      <div role="gridcell" className="row-dur">
        {formatDuration(clip.durationMs)}
      </div>
      <div role="gridcell" className="row-hotkey">
        {hotkeyLabel && <kbd>{hotkeyLabel}</kbd>}
      </div>
      <div role="gridcell" className="row-plays" title={`Last played ${formatAgo(clip.lastPlayedAt)}`}>
        {clip.playCount} plays
      </div>
      <div role="gridcell" className="row-actions">
        <FavButton clip={clip} />
        <MoreButton clip={clip} onMenu={onMenu} />
      </div>
    </div>
  );
});
