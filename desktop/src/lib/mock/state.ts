/** Mutable in-memory state of the mock backend plus event emission and timer bookkeeping. */
import type {
  AppState,
  AudioDeviceInfo,
  AudioDevices,
  ChainSpec,
  Clip,
  Collection,
  DeckInfo,
  EngineStatus,
  Hotkey,
  PairingInfo,
  Preset,
  Profile,
  Settings,
  ToastLevel,
  UpdateInfo,
  Visibility,
} from "../../bindings";
import type { EventName, Events } from "../api";
import { DEFAULT_PRESET_ID, DEFAULT_PROFILE_ID, VB_CABLE_URL, defaultSettings } from "../defaults";
import { estimateChainLatencyMs } from "../effects";
import type { StatusContext } from "../facets";
import { hotkeyClipIds } from "../macro";
import { builtinPresets, sampleUserPresets } from "./presets";
import { builtinProfiles } from "./profiles";
import { runQuery } from "./query";
import { seedClips, seedCollections, seedHotkeys } from "./seed";
import { mockTaxonomy } from "./taxonomy";
import type { WikiFailure } from "./voiceLines";

/** Knobs for the mock (browser defaults favour a lively demo; tests turn timers off). */
export interface MockOptions {
  /** Persist settings in localStorage (browser only). Default true. */
  persist?: boolean;
  /** Emit `app://meters` at ~20 Hz. Default true. */
  meters?: boolean;
  /** Multiplier for simulated latencies (0 = resolve immediately). Default 1. */
  delayScale?: number;
  /** Simulate a phone scanning the QR this long after `begin_pairing` (`null` = never). Default 12000. */
  autoPairAfterMs?: number | null;
  /** Profile the fake foreground watcher reports. Default `pr_valorant`. */
  foregroundProfileId?: string;
  /** Override `settings.ui.onboardingComplete` at start. */
  onboardingComplete?: boolean;
  /** Whether VB-Cable is "installed". Default true. */
  virtualCableInstalled?: boolean;
  /** Playback ticker interval (ms). Default 100. */
  tickMs?: number;
  /** Clock (tests may freeze time). */
  now?: () => number;
  /** Release `check_for_update` finds (`?update` in the browser). Default none: up to date. */
  availableUpdate?: UpdateInfo | null;
}

/** Resolved options. */
export type ResolvedOptions = Required<Omit<MockOptions, "onboardingComplete" | "availableUpdate">> & { onboardingComplete: boolean | undefined };

const STORAGE_KEY = "sounder.mock.settings.v1";

/** Coalescing window for the "clips were played" library notification (the core's `PLAYS_COALESCE`). */
export const PLAYS_COALESCE_MS = 500;

/** One sounding clip. */
export interface Voice {
  voiceId: number;
  clipId: string;
  startedAt: number;
  durMs: number;
  loop: boolean;
  hold: boolean;
  preview: boolean;
}

/** A clip voice waiting for the soundboard to go quiet (overlap policy `queue`). */
export interface QueuedVoice {
  voiceId: number;
  clipId: string;
  durMs: number;
}

type Listener = (payload: never) => void;

/** Mutable mock core state shared by all handler groups, plus timers, events and persistence. */
export class MockState {
  readonly opts: ResolvedOptions;
  settings: Settings;
  clips: Clip[];
  collections: Collection[];
  hotkeys: Hotkey[];
  presets: Preset[];
  profiles: Profile[];
  deck: DeckInfo;
  pairing: PairingInfo | null = null;
  /** Test hook: the hosts `begin_pairing` puts in the code (`null` = `deck.addresses`), as if the server's network cache lagged. */
  pairingHosts: string[] | null = null;
  libraryVersion = 1;
  foregroundProfileId: string;
  ytdlpInstalled = false;
  hotkeysSuspended = false;
  pttHeld = false;
  abBypass = false;
  auditionChain: ChainSpec | null = null;
  voices = new Map<number, Voice>();
  queue: QueuedVoice[] = [];
  starts: number[] = [];
  nextVoiceId = 1;
  xruns = 0;
  /** Version in `get_app_state` (an installed mock update replaces it). */
  version = "0.1.0-mock";
  /** Release `check_for_update` reports; `null` = up to date. */
  availableUpdate: UpdateInfo | null;
  /** `check_for_update` fails with this message, if set (tests). */
  updateCheckError: string | null = null;
  /** `install_update` fails with this message after downloading, if set (tests). */
  updateInstallError: string | null = null;
  /** Simulated Valorant Wiki failure for the voice-line commands (tests). */
  wikiFailure: WikiFailure | null = null;
  /** Hold voice-line downloads until {@link releaseVoiceLines} or a cancel (tests). */
  holdVoiceLines = false;
  /** Voice-line downloads that fail, by line id → error message (tests; the core's `failed` results). */
  voiceLineFailures = new Map<string, string>();
  /** Bumped by `cancel_voice_line_import`. */
  voiceLineCancel = 0;
  private voiceLineWaiters: (() => void)[] = [];
  readonly calls: { cmd: string; args: unknown }[] = [];
  private listeners = new Map<EventName, Set<Listener>>();
  private timers = new Set<ReturnType<typeof setTimeout>>();
  private playsTimer: ReturnType<typeof setTimeout> | null = null;
  private intervals = new Set<ReturnType<typeof setInterval>>();
  private idCounter = 1000;

  constructor(options: MockOptions = {}) {
    this.opts = {
      persist: options.persist ?? true,
      meters: options.meters ?? true,
      delayScale: options.delayScale ?? 1,
      autoPairAfterMs: options.autoPairAfterMs === undefined ? 12_000 : options.autoPairAfterMs,
      foregroundProfileId: options.foregroundProfileId ?? "pr_valorant",
      onboardingComplete: options.onboardingComplete,
      virtualCableInstalled: options.virtualCableInstalled ?? true,
      tickMs: options.tickMs ?? 100,
      now: options.now ?? (() => Date.now()),
    };
    this.availableUpdate = options.availableUpdate ?? null;
    const now = this.now();
    this.settings = this.loadSettings();
    if (this.opts.onboardingComplete !== undefined) this.settings.ui.onboardingComplete = this.opts.onboardingComplete;
    this.clips = seedClips(now);
    this.collections = seedCollections(this.clips);
    this.hotkeys = seedHotkeys(this.clips);
    this.presets = [...builtinPresets(), ...sampleUserPresets()];
    this.profiles = builtinProfiles();
    this.foregroundProfileId = this.opts.foregroundProfileId;
    this.deck = {
      listening: true,
      port: this.settings.deck.port,
      serverId: "srv_7f3a9c2e",
      serverName: this.settings.deck.serverName ?? "PC-RIG",
      addresses: ["192.168.1.42"],
      publicNetwork: false,
      certSha256: "3f9a1c0b7e2d4a6f8b1c3e5d7f9a0b2c4d6e8f0a1b3c5d7e9f1a2b4c6d8e0f2a",
      pairedDevices: [
        { id: "dev_pixel8", name: "Pixel 8", platform: "android 15", pairedAt: now - 20 * 86_400_000, lastSeenAt: now - 5_000, connected: true, rttMs: 18 },
        { id: "dev_tab", name: "Galaxy Tab S9", platform: "android 14", pairedAt: now - 60 * 86_400_000, lastSeenAt: now - 3 * 86_400_000, connected: false, rttMs: null },
      ],
      mdnsAdvertising: true,
      lastError: null,
    };
  }

  now(): number {
    return this.opts.now();
  }

  newId(prefix: string): string {
    this.idCounter += 1;
    return `${prefix}_${this.idCounter.toString(36)}${Math.floor(Math.random() * 1e6).toString(36)}`;
  }

  // ---------------------------------------------------------------- persistence

  private storage(): Storage | null {
    if (!this.opts.persist) return null;
    try {
      return typeof localStorage === "undefined" ? null : localStorage;
    } catch {
      return null;
    }
  }

  private loadSettings(): Settings {
    const base = defaultSettings();
    const raw = this.storage()?.getItem(STORAGE_KEY);
    if (!raw) return base;
    try {
      const saved = JSON.parse(raw) as Partial<Settings>;
      return {
        audio: { ...base.audio, ...saved.audio },
        voice: { ...base.voice, ...saved.voice },
        playback: { ...base.playback, ...saved.playback, spamGuard: { ...base.playback.spamGuard, ...saved.playback?.spamGuard } },
        library: { ...base.library, ...saved.library },
        deck: { ...base.deck, ...saved.deck },
        hotkeys: { ...base.hotkeys, ...saved.hotkeys },
        integrations: { ...base.integrations, ...saved.integrations },
        ui: { ...base.ui, ...saved.ui },
      };
    } catch {
      return base;
    }
  }

  saveSettings(): void {
    try {
      this.storage()?.setItem(STORAGE_KEY, JSON.stringify(this.settings));
    } catch {
      // Storage full or disabled: the mock keeps working in memory.
    }
  }

  // ---------------------------------------------------------------- events & timers

  listen<E extends EventName>(event: E, handler: (payload: Events[E]) => void): () => void {
    let set = this.listeners.get(event);
    if (!set) {
      set = new Set();
      this.listeners.set(event, set);
    }
    const h = handler as Listener;
    set.add(h);
    return () => {
      set.delete(h);
    };
  }

  emit<E extends EventName>(event: E, payload: Events[E]): void {
    const set = this.listeners.get(event);
    if (!set || set.size === 0) return;
    const snapshot = structuredClone(payload);
    queueMicrotask(() => {
      for (const h of [...set]) (h as (p: Events[E]) => void)(snapshot);
    });
  }

  toast(level: ToastLevel, message: string): void {
    this.emit("app://toast", { level, message });
  }

  emitState(): void {
    this.emit("app://state", this.appState());
  }

  bumpLibrary(): void {
    this.libraryVersion += 1;
    this.emit("app://library-changed", { version: this.libraryVersion });
  }

  /**
   * A clip was played. Like the core, plays bump no version but tell the UI once per
   * {@link PLAYS_COALESCE_MS} window, so recents and play counts are refetched.
   */
  notePlay(): void {
    if (this.playsTimer != null) return;
    this.playsTimer = this.setTimeout(() => {
      this.playsTimer = null;
      this.emit("app://library-changed", { version: this.libraryVersion });
    }, PLAYS_COALESCE_MS * this.opts.delayScale);
  }

  setTimeout(fn: () => void, ms: number): ReturnType<typeof setTimeout> {
    const t = setTimeout(() => {
      this.timers.delete(t);
      fn();
    }, ms);
    this.timers.add(t);
    return t;
  }

  clearTimeout(t: ReturnType<typeof setTimeout> | null | undefined): void {
    if (t == null) return;
    clearTimeout(t);
    this.timers.delete(t);
  }

  setInterval(fn: () => void, ms: number): ReturnType<typeof setInterval> {
    const t = setInterval(fn, ms);
    this.intervals.add(t);
    return t;
  }

  clearInterval(t: ReturnType<typeof setInterval> | null | undefined): void {
    if (t == null) return;
    clearInterval(t);
    this.intervals.delete(t);
  }

  /** Simulated latency (scaled; 0 resolves on the next microtask). */
  sleep(ms: number): Promise<void> {
    const d = ms * this.opts.delayScale;
    if (d <= 0) return Promise.resolve();
    return new Promise((resolve) => this.setTimeout(resolve, d));
  }

  /** One simulated voice-line download: waits while {@link holdVoiceLines} is set, else a short latency. */
  voiceLineDownload(): Promise<void> {
    if (!this.holdVoiceLines) return this.sleep(180);
    return new Promise((resolve) => this.voiceLineWaiters.push(resolve));
  }

  /** Let held voice-line downloads finish. */
  releaseVoiceLines(): void {
    this.holdVoiceLines = false;
    const waiters = this.voiceLineWaiters.splice(0);
    for (const w of waiters) w();
  }

  /** Voice-line downloads currently held (tests). */
  get heldVoiceLines(): number {
    return this.voiceLineWaiters.length;
  }

  /** `cancel_voice_line_import`: stop every running import; held downloads return. */
  cancelVoiceLines(): void {
    this.voiceLineCancel += 1;
    const waiters = this.voiceLineWaiters.splice(0);
    for (const w of waiters) w();
  }

  dispose(): void {
    this.voiceLineWaiters.length = 0;
    for (const t of this.timers) clearTimeout(t);
    for (const t of this.intervals) clearInterval(t);
    this.timers.clear();
    this.intervals.clear();
    this.listeners.clear();
  }

  // ---------------------------------------------------------------- derived state

  activeProfile(): Profile {
    const id = this.settings.ui.pinnedProfileId ?? this.foregroundProfileId;
    return this.profiles.find((p) => p.id === id) ?? this.profiles.find((p) => p.id === DEFAULT_PROFILE_ID) ?? this.profiles[0]!;
  }

  visibility(): Visibility {
    const lib = this.settings.library;
    return {
      showExplicit: lib.showExplicit,
      showEarRape: lib.showEarRape,
      hideMisleading: this.activeProfile().competitive && !lib.showMisleadingInCompetitive,
    };
  }

  activePreset(): Preset {
    return this.presets.find((p) => p.id === this.settings.voice.activePresetId) ?? this.presets.find((p) => p.id === DEFAULT_PRESET_ID)!;
  }

  devices(): AudioDevices {
    const d = (name: string, direction: "input" | "output", isDefault = false, isVirtual = false, channels = 2): AudioDeviceInfo => ({
      name,
      direction,
      isDefault,
      isVirtual,
      channels,
      defaultSampleRate: 48000,
    });
    const cable = this.opts.virtualCableInstalled;
    const inputs = [
      d("Microphone (Shure MV7)", "input", true, false, 1),
      d("Headset Microphone (HyperX Cloud II)", "input"),
      ...(cable ? [d("CABLE Output (VB-Audio Virtual Cable)", "input", false, true)] : []),
    ];
    const outputs = [
      d("Headphones (HyperX Cloud II)", "output", true),
      d("Speakers (Realtek(R) Audio)", "output"),
      ...(cable ? [d("CABLE Input (VB-Audio Virtual Cable)", "output", false, true)] : []),
    ];
    return {
      inputs,
      outputs,
      suggestedVirtualOutput: cable ? "CABLE Input (VB-Audio Virtual Cable)" : null,
      suggestedGameInput: cable ? "CABLE Output (VB-Audio Virtual Cable)" : null,
      virtualCableInstalled: cable,
      virtualCableDownloadUrl: VB_CABLE_URL,
    };
  }

  engine(): EngineStatus {
    const dev = this.devices();
    const a = this.settings.audio;
    const input = a.inputDevice ?? dev.inputs.find((i) => i.isDefault)?.name ?? null;
    const virt = a.virtualOutputDevice ?? dev.suggestedVirtualOutput;
    const monitor = a.monitorDevice ?? dev.outputs.find((o) => o.isDefault)?.name ?? null;
    const inputOk = input !== null && dev.inputs.some((i) => i.name === input);
    const virtualOutputOk = virt !== null && dev.outputs.some((o) => o.name === virt);
    const monitorOk = monitor !== null && dev.outputs.some((o) => o.name === monitor);
    const chain = this.auditionChain ?? this.activePreset().chain;
    const chainLatencyMs = estimateChainLatencyMs(chain);
    const fx = this.settings.voice.fxEnabled || this.auditionChain !== null;
    return {
      running: inputOk || virtualOutputOk,
      inputDevice: input,
      virtualOutputDevice: virt,
      monitorDevice: monitor,
      inputOk,
      virtualOutputOk,
      monitorOk,
      estimatedLatencyMs: Math.round((a.bufferMs * 2 + (fx ? chainLatencyMs : 0) + (a.noiseSuppression ? 10 : 0) + 1.5) * 10) / 10,
      chainLatencyMs,
      xruns: this.xruns,
      lastError: virtualOutputOk ? null : "No virtual cable output found. Install VB-Audio Virtual Cable, then restart audio.",
    };
  }

  appState(): AppState {
    const profile = this.activeProfile();
    return {
      version: this.version,
      platform: "windows",
      settings: structuredClone(this.settings),
      engine: this.engine(),
      activeProfileId: profile.id,
      profileAuto: this.settings.ui.pinnedProfileId === null,
      deck: structuredClone({ ...this.deck, port: this.settings.deck.port, serverName: this.settings.deck.serverName ?? "PC-RIG" }),
      libraryVersion: this.libraryVersion,
      dataDir: "C:\\Users\\you\\AppData\\Roaming\\com.sounder.app",
    };
  }

  /** Clip ids that appear on any deck page (favorites, on-deck collections, agent pages). */
  deckClipIds(): Set<string> {
    const ids = new Set<string>();
    if (this.settings.deck.favoritesPage) for (const c of this.clips) if (c.isFavorite) ids.add(c.id);
    const status: StatusContext = { hotkeyClipIds: new Set(), deckClipIds: new Set(), now: this.now() };
    for (const col of this.collections) {
      if (!col.onDeck) continue;
      if (col.kind.type === "manual") col.kind.clipIds.forEach((id) => ids.add(id));
      else {
        const page = runQuery({ ...col.kind.query, limit: null, offset: null }, { clips: this.clips, collections: this.collections, taxonomy: [], status, visibility: this.visibility() });
        page.clips.forEach((c) => ids.add(c.id));
      }
    }
    if (this.settings.deck.agentPages) for (const c of this.clips) if (c.tags.agent?.length) ids.add(c.id);
    return ids;
  }

  statusContext(): StatusContext {
    const hk = new Set<string>();
    for (const h of this.hotkeys) if (h.enabled) hotkeyClipIds(h).forEach((id) => hk.add(id));
    return { hotkeyClipIds: hk, deckClipIds: this.deckClipIds(), now: this.now() };
  }

  taxonomy() {
    const tax = mockTaxonomy();
    const custom = tax.find((d) => d.facet === "custom");
    if (custom) {
      const values = new Set<string>();
      for (const c of this.clips) c.tags.custom?.forEach((v) => values.add(v));
      custom.values = [...values].sort().map((id) => ({ id, label: id, emoji: null, description: null, hiddenByDefault: false }));
    }
    return tax;
  }

  findClip(id: string): Clip {
    const c = this.clips.find((x) => x.id === id);
    if (!c) throw new Error(`Clip not found: ${id}`);
    return c;
  }

  replaceClip(clip: Clip): void {
    this.clips = this.clips.map((c) => (c.id === clip.id ? clip : c));
  }
}
