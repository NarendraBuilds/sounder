/** Bottom bar: sounding clips with progress, the queue, soundboard volume and polyphony. */
import { useEffect } from "react";
import type { PlaybackEvent } from "../bindings";
import { Icon } from "../components/Icon";
import { Slider } from "../components/controls";
import { useDebouncedCallback } from "../hooks/timing";
import { formatDb, formatDuration } from "../lib/format";
import { setVolume, stopAll, stopClip } from "../store/actions";
import { useApp } from "../store/app";
import { useClipCache, useClipLabel } from "../store/clips";
import { useMeters, usePlayback } from "../store/live";

function VoiceItem({ voice }: { voice: PlaybackEvent }) {
  const label = useClipLabel(voice.clipId);
  const frac = voice.durMs > 0 ? Math.min(1, voice.posMs / voice.durMs) : 0;
  const name = label?.name ?? "Loading…";
  return (
    <li className="np-item" style={{ ["--tile-color" as string]: label?.color ?? "#5b6cff" }}>
      <span className="np-emoji" aria-hidden="true">
        {label?.emoji ?? "🔊"}
      </span>
      <div className="np-info">
        <span className="np-name">{name}</span>
        <div
          className="np-progress"
          role="progressbar"
          aria-label={`${name} progress`}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round(frac * 100)}
        >
          <div style={{ width: `${frac * 100}%` }} />
        </div>
      </div>
      <span className="np-time">
        {formatDuration(voice.posMs)} / {formatDuration(voice.durMs)}
      </span>
      <button type="button" className="icon-btn" aria-label={`Stop ${name}`} onClick={() => void stopClip(voice.clipId)}>
        <Icon name="stop" size={14} />
      </button>
    </li>
  );
}

/** Bottom bar: sounding clips with progress, the queue, soundboard volume and polyphony. */
export function NowPlaying() {
  const voices = usePlayback((s) => s.voices);
  const queued = usePlayback((s) => s.queued);
  const ensure = useClipCache((s) => s.ensure);
  const soundboardDb = useApp((s) => s.state?.settings.audio.soundboardVolumeDb ?? 0);
  const polyphony = useApp((s) => s.state?.settings.playback.maxPolyphony ?? 8);
  const active = useMeters((s) => s.meters?.activeClips);
  const list = Object.values(voices).sort((a, b) => a.voiceId - b.voiceId);
  const saveVolume = useDebouncedCallback((db: number) => void setVolume("soundboard", db), 150);

  const ids = [...list.map((v) => v.clipId), ...queued].join("|");
  useEffect(() => {
    if (ids) ensure(ids.split("|"));
  }, [ids, ensure]);

  return (
    <footer className="nowplaying" aria-label="Now playing">
      <div className="np-list-wrap">
        {list.length === 0 ? (
          <span className="np-empty">Nothing playing. Click a tile, or press its hotkey in game.</span>
        ) : (
          <ul className="np-list">
            {list.map((v) => (
              <VoiceItem key={v.voiceId} voice={v} />
            ))}
          </ul>
        )}
        {queued.length > 0 && <span className="badge badge-accent">{queued.length} queued</span>}
      </div>
      <div className="np-side">
        <span className="np-poly" title="Clips sounding / polyphony limit">
          {active ?? list.length}/{polyphony}
        </span>
        <Slider className="np-volume" label="Soundboard" value={soundboardDb} min={-30} max={6} step={0.5} format={(v) => formatDb(v)} onChange={saveVolume} />
        <button type="button" className="btn btn-sm" disabled={list.length === 0 && queued.length === 0} onClick={() => void stopAll()}>
          Stop all
        </button>
      </div>
    </footer>
  );
}
