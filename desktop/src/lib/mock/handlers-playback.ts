/** Mock handlers: clip playback (modes, overlap, polyphony, spam guard), the progress ticker and live meters. */
import type { Clip, Meters, PlayOutcome } from "../../bindings";
import { hiddenByVisibility } from "./query";
import type { MockState, QueuedVoice, Voice } from "./state";
import type { HandlerGroup } from "./types";

type PlaybackCommands = "play_clip" | "release_clip" | "preview_clip" | "stop_clip" | "stop_all" | "panic";

const tickers = new WeakMap<MockState, ReturnType<typeof setInterval>>();

function emitVoice(s: MockState, v: Voice, state: "playing" | "stopped", posMs: number): void {
  s.emit("app://playback", { clipId: v.clipId, voiceId: v.voiceId, state, posMs: Math.max(0, Math.round(posMs)), durMs: v.durMs });
}

/** Stop one voice and announce it. */
export function stopVoice(s: MockState, v: Voice): void {
  if (!s.voices.delete(v.voiceId)) return;
  emitVoice(s, v, "stopped", s.now() - v.startedAt);
}

/** Drop queued voices matching `pred`, announcing each as stopped (as the engine does). */
export function dropQueued(s: MockState, pred: (q: QueuedVoice) => boolean): void {
  const dropped = s.queue.filter(pred);
  if (dropped.length === 0) return;
  s.queue = s.queue.filter((q) => !pred(q));
  for (const q of dropped) s.emit("app://playback", { clipId: q.clipId, voiceId: q.voiceId, state: "stopped", posMs: 0, durMs: q.durMs });
}

function stopWhere(s: MockState, pred: (v: Voice) => boolean): number {
  let n = 0;
  for (const v of [...s.voices.values()]) {
    if (pred(v)) {
      stopVoice(s, v);
      n++;
    }
  }
  return n;
}

function liveVoices(s: MockState, includePreviews = false): Voice[] {
  return [...s.voices.values()].filter((v) => includePreviews || !v.preview);
}

function ensureTicker(s: MockState): void {
  if (tickers.has(s)) return;
  const t = s.setInterval(() => tick(s), s.opts.tickMs);
  tickers.set(s, t);
}

function stopTickerIfIdle(s: MockState): void {
  if (s.voices.size > 0) return;
  const t = tickers.get(s);
  if (t !== undefined) {
    s.clearInterval(t);
    tickers.delete(s);
  }
}

/** Advance every voice: emit progress, wrap loops, finish ended clips, start queued ones. */
export function tick(s: MockState): void {
  const now = s.now();
  for (const v of [...s.voices.values()]) {
    let pos = now - v.startedAt;
    if (pos >= v.durMs) {
      if (v.loop && v.durMs > 0) {
        v.startedAt += Math.floor(pos / v.durMs) * v.durMs;
        pos = now - v.startedAt;
      } else {
        stopVoice(s, v);
        continue;
      }
    }
    emitVoice(s, v, "playing", pos);
  }
  if (s.queue.length > 0 && liveVoices(s).length === 0) {
    const next = s.queue.shift()!;
    const clip = s.clips.find((c) => c.id === next.clipId);
    if (clip) startVoice(s, clip, false, next.voiceId);
  }
  stopTickerIfIdle(s);
}

/** Start a voice (a queued voice keeps the id it was queued with). */
function startVoice(s: MockState, clip: Clip, preview: boolean, voiceId = s.nextVoiceId++): Voice {
  const limit = Math.max(1, s.settings.playback.maxPolyphony);
  const sounding = [...s.voices.values()].sort((a, b) => a.startedAt - b.startedAt);
  while (sounding.length >= limit) stopVoice(s, sounding.shift()!);
  const v: Voice = {
    voiceId,
    clipId: clip.id,
    startedAt: s.now(),
    durMs: Math.max(1, clip.durationMs),
    loop: !preview && clip.settings.playbackMode === "loop",
    hold: !preview && clip.settings.playbackMode === "holdToPlay",
    preview,
  };
  s.voices.set(v.voiceId, v);
  if (!preview) {
    const now = s.now();
    s.starts.push(now);
    s.starts = s.starts.filter((t) => now - t < 60_000);
    s.replaceClip({ ...clip, playCount: clip.playCount + 1, lastPlayedAt: now });
    s.notePlay();
  }
  emitVoice(s, v, "playing", 0);
  ensureTicker(s);
  return v;
}

/** Why the clip may not be played right now, or `null`. */
function blockReason(s: MockState, clip: Clip): string | null {
  const vis = s.visibility();
  if (!hiddenByVisibility(clip, vis)) return null;
  if (vis.hideMisleading && clip.misleading) return `Misleading game sounds are disabled in the ${s.activeProfile().name} profile`;
  if (clip.contentRating === "explicit") return "Explicit clips are hidden. Enable them in Settings → Library";
  return "Ear-rape clips are hidden. Enable them in Settings → Library";
}

/** Milliseconds until the spam guard lets another clip through (0 = allowed now). */
export function spamGuardWait(s: MockState): number {
  const g = s.settings.playback.spamGuard;
  if (!g.enabled) return 0;
  const now = s.now();
  const recent = s.starts.filter((t) => now - t < 60_000);
  const last = recent.length > 0 ? recent[recent.length - 1]! : null;
  let wait = 0;
  if (last !== null && now - last < g.minIntervalMs) wait = g.minIntervalMs - (now - last);
  if (recent.length >= Math.max(1, g.maxPerMinute)) wait = Math.max(wait, recent[recent.length - g.maxPerMinute]! + 60_000 - now);
  return Math.max(0, Math.ceil(wait));
}

/** Clip playback (press/release, overlap policies, spam guard) and progress event handlers. */
export function playbackHandlers(s: MockState): HandlerGroup<PlaybackCommands> {
  return {
    play_clip: ({ clipId }): PlayOutcome => {
      const clip = s.findClip(clipId);
      const reason = blockReason(s, clip);
      if (reason) return { type: "blocked", reason };

      const mine = liveVoices(s).filter((v) => v.clipId === clipId);
      const queuedMine = s.queue.some((q) => q.clipId === clipId);
      const mode = clip.settings.playbackMode;
      if ((mine.length > 0 || queuedMine) && (mode === "playStop" || mode === "loop")) {
        mine.forEach((v) => stopVoice(s, v));
        dropQueued(s, (q) => q.clipId === clipId);
        stopTickerIfIdle(s);
        return { type: "stopped" };
      }

      const wait = spamGuardWait(s);
      if (wait > 0) return { type: "rateLimited", retryAfterMs: wait };

      mine.forEach((v) => stopVoice(s, v));
      dropQueued(s, (q) => q.clipId === clipId);
      const others = liveVoices(s).filter((v) => v.clipId !== clipId);
      if (clip.settings.overlap === "queue" && others.length > 0) {
        const q: QueuedVoice = { voiceId: s.nextVoiceId++, clipId, durMs: Math.max(1, clip.durationMs) };
        s.queue.push(q);
        s.emit("app://playback", { clipId, voiceId: q.voiceId, state: "queued", posMs: 0, durMs: clip.durationMs });
        return { type: "queued" };
      }
      if (clip.settings.overlap === "stopOthers") {
        others.forEach((v) => stopVoice(s, v));
        dropQueued(s, () => true);
      }
      const v = startVoice(s, clip, false);
      return { type: "started", voiceId: v.voiceId };
    },

    release_clip: ({ clipId }) => {
      stopWhere(s, (v) => v.clipId === clipId && v.hold);
      stopTickerIfIdle(s);
      return null;
    },

    preview_clip: ({ clipId }) => {
      const clip = s.findClip(clipId);
      stopWhere(s, (v) => v.preview);
      startVoice(s, clip, true);
      return null;
    },

    stop_clip: ({ clipId }) => {
      s.findClip(clipId);
      dropQueued(s, (q) => q.clipId === clipId);
      stopWhere(s, (v) => v.clipId === clipId);
      stopTickerIfIdle(s);
      return null;
    },

    stop_all: () => {
      dropQueued(s, () => true);
      stopWhere(s, () => true);
      stopTickerIfIdle(s);
      return null;
    },

    panic: () => {
      dropQueued(s, () => true);
      stopWhere(s, () => true);
      stopTickerIfIdle(s);
      s.settings.voice.fxEnabled = false;
      s.auditionChain = null;
      s.abBypass = false;
      s.saveSettings();
      s.emitState();
      // The real engine also mutes the soundboard until the next clip; the mock is silent anyway.
      s.toast("warning", "Panic: all clips stopped and voice FX bypassed");
      return null;
    },
  };
}

/** Plausible speech-like mic level (dBFS) for time `t` seconds. */
function speechLevel(t: number, rand: number): number {
  const phrase = Math.max(0, Math.sin(2 * Math.PI * 0.23 * t) + 0.35);
  const syllable = 0.55 + 0.45 * Math.abs(Math.sin(2 * Math.PI * 3.7 * t + Math.sin(t)));
  const env = Math.min(1, phrase) * syllable;
  return -62 + 44 * env + (rand - 0.5) * 4;
}

/** Compute one meters frame from the mock state (pure apart from `Math.random`). */
export function computeMeters(s: MockState, gate: { lastOpenAt: number }): Meters {
  const now = s.now();
  const a = s.settings.audio;
  const rms = a.micMuted ? -120 : Math.min(-3, speechLevel(now / 1000, Math.random()) + a.micGainDb);
  const peak = a.micMuted ? -120 : Math.min(0, rms + 6 + Math.random() * 4);
  const rawOpen = a.micMuted ? false : a.gateMode === "alwaysOpen" ? true : a.gateMode === "sounderPtt" ? s.pttHeld : rms > a.vadThresholdDb;
  if (rawOpen) gate.lastOpenAt = now;
  const gateOpen = !a.micMuted && (rawOpen || now - gate.lastOpenAt < a.gateReleaseMs);

  const clips = liveVoices(s);
  const loud = clips.some((v) => {
    const c = s.clips.find((x) => x.id === v.clipId);
    return c?.loudnessProfile === "loud" || c?.loudnessProfile === "earRape";
  });
  const ducking = a.duckingEnabled && clips.length > 0 ? a.duckingDb : 0;
  const voiceOut = gateOpen ? peak + a.voiceVolumeDb - ducking : -120;
  const clipOut = clips.length > 0 ? -7 + a.soundboardVolumeDb + Math.random() * 3 + (loud ? 9 : 0) + Math.log2(clips.length) * 2 : -120;
  const mixed = Math.max(voiceOut, clipOut);
  const ceiling = a.allowLoudClips ? -0.1 : a.limiterCeilingDb;
  const reduction = Math.max(0, mixed - ceiling);
  const fx = s.settings.voice.fxEnabled || s.auditionChain !== null;
  return {
    micRmsDb: Math.round(rms * 10) / 10,
    micPeakDb: Math.round(peak * 10) / 10,
    outputPeakDb: Math.round(Math.max(-120, Math.min(ceiling, mixed)) * 10) / 10,
    limiterReductionDb: Math.round(reduction * 10) / 10,
    gateOpen,
    activeClips: s.voices.size,
    dspLoad: Math.round((0.06 + (fx ? 0.14 : 0) + s.voices.size * 0.02 + Math.random() * 0.03) * 1000) / 1000,
  };
}

/** Start emitting `app://meters` at 20 Hz. */
export function startMeters(s: MockState): void {
  const gate = { lastOpenAt: 0 };
  s.setInterval(() => s.emit("app://meters", computeMeters(s, gate)), 50);
}
