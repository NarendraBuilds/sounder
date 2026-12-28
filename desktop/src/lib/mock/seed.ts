/**
 * Seeded mock library: ~65 clips covering every facet (all meme types, several Valorant agents and
 * line types, SFX, music stings, every source/license/rating/loudness), plus hotkeys and collections.
 */
import type { Clip, Collection, ContentRating, Facet, Hotkey, License, LoudnessProfile, PlaybackMode } from "../../bindings";
import { defaultClipSettings } from "../defaults";
import { agentRole } from "../valorant";

const DAY = 24 * 3600 * 1000;

interface SeedOpts {
  rating?: ContentRating;
  loudness?: LoudnessProfile;
  misleading?: boolean;
  source?: string;
  license?: License;
  attribution?: string;
  url?: string;
  transcript?: string;
  fav?: boolean;
  plays?: number;
  /** Days since import. */
  age?: number;
  /** Minutes since the last play (requires plays > 0). */
  lastPlayed?: number;
  mode?: PlaybackMode;
  color?: string;
}

type Tags = Partial<Record<Facet, string[]>>;

const MEME_COLORS = ["#f59e0b", "#ec4899", "#8b5cf6", "#22c55e", "#06b6d4", "#ef4444", "#3b82f6", "#14b8a6"];

/** Small deterministic hash (FNV-1a) used for stable pseudo-random values. */
export function hashString(s: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return h >>> 0;
}

/** Deterministic PRNG (mulberry32). */
export function prng(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function slug(name: string): string {
  return name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
}

function makeClip(index: number, name: string, emoji: string, durationMs: number, tags: Tags, o: SeedOpts, now: number): Clip {
  const id = `c_${String(index + 1).padStart(3, "0")}_${slug(name).slice(0, 24)}`;
  const rand = prng(hashString(id));
  const createdAt = now - Math.round((o.age ?? 20 + Math.floor(rand() * 200)) * DAY);
  const plays = o.plays ?? Math.floor(rand() * 40);
  const lastPlayedAt = plays > 0 ? now - Math.round((o.lastPlayed ?? 60 * (1 + Math.floor(rand() * 400))) * 60_000) : null;
  const sourceId = o.source ?? "myinstants";
  const license: License = o.license ?? (sourceId === "starter-pack" ? "generated" : "personalUse");
  const lufs = o.loudness === "earRape" ? -4.5 : o.loudness === "loud" ? -9 : -16 - rand() * 6;
  const settings = {
    ...defaultClipSettings(),
    emoji,
    color: o.color ?? MEME_COLORS[index % MEME_COLORS.length]!,
    playbackMode: o.mode ?? "playRestart",
  };
  return {
    id,
    name,
    fileName: `${id}.${sourceId === "local" ? "wav" : "mp3"}`,
    sourceDurationMs: durationMs + Math.round(rand() * 300),
    durationMs,
    sourceSampleRate: 44100,
    sourceChannels: rand() > 0.5 ? 2 : 1,
    lufs: Math.round(lufs * 10) / 10,
    peakDbtp: Math.min(0, Math.round((lufs + 12 + rand() * 4) * 10) / 10),
    normGainDb: Math.round((-16 - lufs) * 10) / 10,
    createdAt,
    playCount: plays,
    lastPlayedAt,
    isFavorite: false,
    favoriteOrder: null,
    contentRating: o.rating ?? "clean",
    loudnessProfile: o.loudness ?? "normal",
    misleading: o.misleading ?? false,
    transcript: o.transcript ?? null,
    tags,
    provenance: {
      sourceId,
      sourceUrl: o.url ?? (sourceId === "local" || sourceId === "starter-pack" ? null : `https://example.com/${sourceId}/${slug(name)}`),
      license,
      attribution: o.attribution ?? null,
      importedAt: createdAt,
    },
    settings,
  };
}

/** Clip specs: [name, emoji, durationMs, tags, options]. */
type Spec = [string, string, number, Tags, SeedOpts?];

const meme = (memeType: string[], mood: string[], extra: Tags = {}): Tags => ({ category: ["memes"], memeType, mood, language: ["en"], ...extra });

function val(agent: string, lineType: string[], extra: Tags = {}): Tags {
  const role = agentRole(agent);
  return {
    category: ["valorant"],
    agent: [agent],
    ...(role ? { role: [role] } : {}),
    lineType,
    language: ["en"],
    ...extra,
  };
}

const VALORANT_RED = "#ff4655";

const SPECS: Spec[] = [
  // ---- memes: every meme type ----
  ["Vine Boom", "💥", 900, meme(["reaction"], ["funny"], { era: ["vine-era"] }), { fav: true, plays: 214, lastPlayed: 12 }],
  ["Bruh", "😐", 700, meme(["reaction"], ["funny", "sarcastic"], { era: ["classic"] }), { fav: true, plays: 120, lastPlayed: 45, transcript: "bruh" }],
  ["Metal Pipe Falling", "🔩", 1600, meme(["reaction"], ["funny"], { era: ["2020s"] }), { fav: true, plays: 88, lastPlayed: 90 }],
  ["Wow (Owen)", "😮", 1100, meme(["reaction", "movie-tv"], ["funny"], { era: ["classic"] }), { transcript: "wow" }],
  ["Sad Violin", "🎻", 6500, meme(["fail-sad"], ["sad", "sarcastic"], { era: ["classic"] }), { plays: 30 }],
  ["Fail Horn", "📯", 2400, meme(["fail-sad"], ["funny", "sad"], { era: ["classic"] })],
  ["Moye Moye", "🥲", 4200, meme(["fail-sad", "regional-desi"], ["sad", "funny"], { language: ["hi"], era: ["trending"] }), { source: "instagram", age: 2, plays: 3, lastPlayed: 200 }],
  ["Airhorn", "📢", 2000, meme(["hype-victory"], ["hype"], { era: ["classic"] }), { fav: true, loudness: "loud", plays: 160, lastPlayed: 5 }],
  ["Let's Gooo", "🙌", 1500, meme(["hype-victory"], ["hype"], { era: ["2020s"] }), { plays: 64, transcript: "let's gooo" }],
  ["Sheesh", "🥶", 1900, meme(["hype-victory"], ["hype", "funny"], { era: ["2020s"] }), { source: "tiktok", transcript: "sheeeesh" }],
  ["Emotional Damage", "💔", 1800, meme(["taunt-roast"], ["toxic-lite", "funny"], { era: ["2020s"] }), { rating: "mild", fav: true, plays: 75, transcript: "emotional damage" }],
  ["Skill Issue", "🎮", 1200, meme(["taunt-roast", "tts-brainrot"], ["sarcastic", "toxic-lite"], { era: ["trending"] }), { source: "tiktok", age: 1, plays: 0, transcript: "skill issue" }],
  ["Oh Hell Nah", "🙅", 1400, meme(["taunt-roast"], ["rage", "funny"], { era: ["2020s"] }), { rating: "explicit", transcript: "oh hell nah" }],
  ["Inception BWAAA", "🎺", 3500, meme(["suspense"], ["scary"], { era: ["classic"] }), { loudness: "loud" }],
  ["Think Music", "⏳", 30000, meme(["suspense", "music-sting"], ["funny"], { era: ["classic"] }), { mode: "playStop", source: "youtube" }],
  ["Huh? Cat", "🐱", 800, meme(["confusion-absurd"], ["funny"], { era: ["trending"] }), { source: "tiktok", age: 3 }],
  ["Bing Chilling", "🍦", 3000, meme(["confusion-absurd", "regional-other"], ["funny", "cringe"], { era: ["2020s"], language: ["en", "other"] })],
  ["Yay Kids", "🎉", 1500, meme(["wholesome"], ["wholesome", "hype"]), { license: "personalUse" }],
  ["Aww", "🥰", 1200, meme(["wholesome"], ["wholesome"]), { plays: 0 }],
  ["Jump Scare Scream", "👻", 1100, meme(["scare"], ["scary"]), { loudness: "loud" }],
  ["Bass-Boosted Bruh", "🔊", 1000, meme(["bass-boosted", "reaction"], ["funny"]), { loudness: "earRape", source: "reddit" }],
  ["Phonk Drop", "🎵", 7000, meme(["music-sting"], ["hype"], { era: ["trending"] }), { source: "youtube", mode: "playStop", age: 4 }],
  ["Rizz Music", "😏", 9000, meme(["music-sting"], ["funny", "cringe"], { era: ["trending"] }), { source: "tiktok", mode: "loop", age: 5 }],
  ["I'll Be Back", "🕶️", 1500, meme(["movie-tv"], ["funny"], { era: ["classic"] }), { transcript: "I'll be back" }],
  ["Nani?!", "🍥", 900, meme(["anime"], ["funny"], { language: ["ja"] }), { transcript: "nani" }],
  ["Ara Ara", "🦊", 1700, meme(["anime"], ["funny", "cringe"], { language: ["ja"] }), { rating: "mild", transcript: "ara ara" }],
  ["Minecraft Oof", "🧱", 400, meme(["gaming"], ["funny"], { era: ["classic"] }), { fav: true, plays: 140 }],
  ["Mario Coin", "🪙", 600, meme(["gaming"], ["wholesome"], { era: ["classic"] })],
  ["GTA Wasted", "💀", 3800, meme(["gaming", "fail-sad"], ["sad", "funny"], { era: ["classic"] })],
  ["Bhai Kya Kar Raha Hai", "🤦", 2500, meme(["regional-desi"], ["funny", "sarcastic"], { language: ["hi"] }), { source: "instagram", transcript: "bhai kya kar raha hai tu" }],
  ["Vanakkam Da Mapla", "🙏", 2100, meme(["regional-desi"], ["funny", "wholesome"], { language: ["ta"] }), { source: "youtube" }],
  ["Que Pasa", "🌮", 1300, meme(["regional-other"], ["funny"], { language: ["es"] })],
  ["SIUUU", "⚽", 1600, meme(["regional-other", "hype-victory"], ["hype"], { language: ["pt-br"] }), { source: "youtube", transcript: "siuuu" }],
  ["Skibidi TTS", "🧠", 2200, meme(["tts-brainrot"], ["cringe", "funny"], { era: ["trending"] }), { source: "tiktok", age: 1, plays: 0 }],
  ["Road Work Ahead", "🚧", 2600, meme(["vine-classic"], ["funny"], { era: ["vine-era"] }), { transcript: "road work ahead? uh yeah I sure hope it does" }],
  ["Why Are You Running", "🏃", 2100, meme(["vine-classic"], ["funny"], { era: ["vine-era"] }), { transcript: "why are you running" }],

  // ---- Valorant ----
  ["Jett – Watch This", "🌪️", 1400, val("jett", ["ultimate"]), { source: "valorant-wiki", fav: true, plays: 54, color: VALORANT_RED, transcript: "watch this" }],
  ["Jett – Get Out of My Way", "🗡️", 1700, val("jett", ["ultimate-enemy"]), { source: "valorant-wiki", color: VALORANT_RED, transcript: "get out of my way" }],
  ["Jett – Ult (Japanese)", "🌸", 1500, val("jett", ["ultimate", "localized"], { language: ["ja"] }), { source: "youtube", color: VALORANT_RED }],
  ["Phoenix – Joke's Over", "🔥", 1900, val("phoenix", ["ultimate-enemy"]), { source: "valorant-wiki", color: VALORANT_RED, transcript: "joke's over, you're dead" }],
  ["Phoenix – Come On, Let's Go", "🔥", 1600, val("phoenix", ["ultimate"]), { source: "valorant-wiki", color: VALORANT_RED }],
  ["Raze – Fire in the Hole", "💣", 1300, val("raze", ["ability-callout"]), { source: "valorant-wiki", color: VALORANT_RED }],
  ["Reyna – Lock-in", "👁️", 3200, val("reyna", ["select-lock-in"]), { source: "valorant-wiki", color: VALORANT_RED, age: 6 }],
  ["Sova – Nowhere to Run", "🏹", 1800, val("sova", ["ultimate-enemy"]), { source: "valorant-wiki", color: VALORANT_RED, transcript: "nowhere to run" }],
  ["Sova – Show Me", "🦉", 1100, val("sova", ["ability-callout"]), { source: "youtube", color: VALORANT_RED }],
  ["KAY/O – Null Command", "🤖", 2000, val("kay-o", ["ultimate"]), { source: "valorant-wiki", color: VALORANT_RED }],
  ["Brimstone – Prepare for Hellfire", "☄️", 2300, val("brimstone", ["ultimate-enemy"]), { source: "valorant-wiki", color: VALORANT_RED, transcript: "prepare for hellfire" }],
  ["Omen – Scatter", "🌑", 1200, val("omen", ["ultimate-enemy"]), { source: "valorant-wiki", color: VALORANT_RED }],
  ["Sage – Your Duty Is Not Over", "💚", 2400, val("sage", ["ultimate"]), { source: "valorant-wiki", color: VALORANT_RED }],
  ["Killjoy – You Should Run", "🐝", 1700, val("killjoy", ["ultimate-enemy"]), { source: "valorant-wiki", color: VALORANT_RED }],
  ["Phoenix vs Jett Banter", "🗨️", 6200, val("phoenix", ["agent-interaction"], { agent: ["phoenix", "jett"], role: ["duelist"] }), { source: "youtube", color: VALORANT_RED }],
  ["Spike Planted", "💣", 1500, val("announcer", ["spike", "announcer-system"]), { source: "valorant-wiki", color: "#64748b" }],
  ["Last Round", "⏱️", 1200, val("announcer", ["announcer-system"]), { source: "valorant-wiki", color: "#64748b" }],
  ["Ace!", "🏆", 900, val("announcer", ["kill", "ace-clutch"]), { source: "valorant-wiki", fav: true, plays: 33, color: "#f59e0b" }],
  ["Victory", "🏁", 3400, val("announcer", ["match-end"]), { source: "valorant-wiki", color: "#22c55e" }],
  ["Buy Phase Start", "🛒", 2600, val("announcer", ["round-start"]), { source: "valorant-wiki", color: "#64748b", plays: 0 }],
  ["Spike Beeping (fake)", "🚨", 12000, val("system", ["sfx", "spike"]), { source: "youtube", misleading: true, mode: "loop", color: "#ef4444" }],
  ["Footsteps Behind You", "👣", 4000, val("system", ["sfx"]), { source: "youtube", misleading: true, color: "#ef4444" }],
  ["Operator Shot", "🔭", 700, val("system", ["sfx"], { category: ["valorant", "sfx"] }), { source: "youtube", loudness: "loud", color: "#64748b" }],

  // ---- SFX & others ----
  ["Drum Roll", "🥁", 5200, { category: ["sfx"], mood: ["hype"] }, { source: "freesound", license: "ccBy", attribution: "\"Drum Roll\" by snarepro (freesound.org) — CC-BY 4.0", plays: 8 }],
  ["Rimshot", "🥁", 1100, { category: ["sfx"], mood: ["funny", "sarcastic"] }, { source: "freesound", license: "ccBy", attribution: "\"Ba Dum Tss\" by kaonaya (freesound.org) — CC-BY 4.0" }],
  ["Record Scratch", "💿", 900, { category: ["sfx"], mood: ["funny"] }, { source: "pixabay", license: "pixabay" }],
  ["Applause", "👏", 8500, { category: ["sfx"], mood: ["hype", "wholesome"] }, { source: "freesound", license: "cc0" }],
  ["Crickets", "🦗", 4000, { category: ["sfx"], mood: ["funny", "sarcastic"] }, { source: "freesound", license: "ccByNc", attribution: "\"Night crickets\" by inchadney (freesound.org) — CC-BY-NC 4.0" }],
  ["Ding", "✅", 350, { category: ["sfx"], mood: ["wholesome"] }, { source: "starter-pack", license: "generated", plays: 0 }],
  ["Wrong Buzzer", "❌", 1200, { category: ["sfx", "gaming"], mood: ["funny"] }, { source: "starter-pack", license: "generated" }],
  ["Dun Dun Duuun", "🎹", 2900, { category: ["music-stings"], mood: ["scary", "funny"], era: ["classic"] }, { source: "starter-pack", license: "generated" }],
  ["Win Fanfare", "🎺", 4100, { category: ["music-stings", "gaming"], mood: ["hype"] }, { source: "pixabay", license: "pixabay" }],
  ["Here's Johnny", "🪓", 2000, { category: ["movie-tv"], mood: ["scary"], language: ["en"], era: ["classic"] }, { source: "youtube", transcript: "here's johnny" }],
  ["Omae Wa Mou", "👊", 2700, { category: ["anime"], mood: ["hype"], language: ["ja"] }, { source: "youtube", transcript: "omae wa mou shindeiru" }],
  ["Respawn Chime", "🎮", 800, { category: ["gaming"], mood: ["wholesome"] }, { source: "pack", license: "cc0" }],
  ["My Evil Laugh", "😈", 3300, { category: ["custom"], mood: ["funny"], custom: ["me", "recording"] }, { source: "local", license: "personalUse", age: 0, plays: 0 }],
  ["Squad Callout – Rotate B", "📣", 1800, { category: ["custom", "valorant"], custom: ["callouts"], lineType: ["ability-callout"] }, { source: "local", age: 2 }],
];

/** Build the seeded clips relative to `now`. Favorites get ascending `favoriteOrder`. */
export function seedClips(now: number): Clip[] {
  let favOrder = 0;
  return SPECS.map(([name, emoji, ms, tags, opts], i) => {
    const clip = makeClip(i, name, emoji, ms, tags, opts ?? {}, now);
    if (opts?.fav) {
      clip.isFavorite = true;
      clip.favoriteOrder = favOrder++;
    }
    return clip;
  });
}

function byName(clips: Clip[], name: string): string {
  return clips.find((c) => c.name === name)?.id ?? clips[0]!.id;
}

/** Seeded hotkeys referencing seeded clips. */
export function seedHotkeys(clips: Clip[]): Hotkey[] {
  return [
    { id: "hk_vine", name: "Vine Boom", enabled: true, profileId: null, trigger: { type: "shortcut", accelerator: "Numpad1" }, steps: [{ type: "playClip", clipId: byName(clips, "Vine Boom") }] },
    { id: "hk_airhorn", name: "Airhorn", enabled: true, profileId: null, trigger: { type: "shortcut", accelerator: "Numpad2" }, steps: [{ type: "playClip", clipId: byName(clips, "Airhorn") }] },
    { id: "hk_bruh", name: "Bruh", enabled: true, profileId: null, trigger: { type: "shortcut", accelerator: "CommandOrControl+Alt+1" }, steps: [{ type: "playClip", clipId: byName(clips, "Bruh") }] },
    { id: "hk_jett", name: "Jett ult", enabled: true, profileId: "pr_valorant", trigger: { type: "shortcut", accelerator: "Mouse5" }, steps: [{ type: "playClip", clipId: byName(clips, "Jett – Watch This") }] },
    {
      id: "hk_demon_phonk",
      name: "Demon + Phonk",
      enabled: true,
      profileId: null,
      trigger: { type: "chord", leader: "CommandOrControl+Alt+P", key: "1", timeoutMs: 1000 },
      steps: [
        { type: "setPreset", presetId: "p_demon" },
        { type: "setFx", enabled: true },
        { type: "wait", ms: 200 },
        { type: "playClip", clipId: byName(clips, "Phonk Drop") },
      ],
    },
    { id: "hk_ace", name: "Ace double-tap", enabled: true, profileId: "pr_valorant", trigger: { type: "doubleTap", accelerator: "F13", windowMs: 300 }, steps: [{ type: "playClip", clipId: byName(clips, "Ace!") }] },
    { id: "hk_random_roast", name: "Random roast", enabled: false, profileId: null, trigger: { type: "shortcut", accelerator: "CommandOrControl+Alt+R" }, steps: [{ type: "playRandom", collectionId: "col_roast" }] },
  ];
}

/** Seeded collections (manual + smart). */
export function seedCollections(clips: Clip[]): Collection[] {
  return [
    {
      id: "col_clutch",
      name: "Clutch moments",
      emoji: "🏆",
      sort: 0,
      onDeck: true,
      kind: { type: "manual", clipIds: ["Ace!", "Let's Gooo", "Airhorn", "Jett – Watch This", "Victory"].map((n) => byName(clips, n)) },
    },
    {
      id: "col_roast",
      name: "Roast pack",
      emoji: "😏",
      sort: 1,
      onDeck: false,
      kind: { type: "manual", clipIds: ["Emotional Damage", "Skill Issue", "Bruh", "Sad Violin", "Crickets"].map((n) => byName(clips, n)) },
    },
    {
      id: "col_short_hype",
      name: "Short hype",
      emoji: "⚡",
      sort: 2,
      onDeck: false,
      kind: {
        type: "smart",
        query: { text: null, facets: { mood: ["hype"], length: ["micro", "short"] }, collectionId: null, sort: "mostPlayed", limit: null, offset: null, visibility: null },
      },
    },
    {
      id: "col_val_ults",
      name: "Valorant ults",
      emoji: "💫",
      sort: 3,
      onDeck: true,
      kind: {
        type: "smart",
        query: { text: null, facets: { category: ["valorant"], lineType: ["ultimate", "ultimate-enemy"] }, collectionId: null, sort: "name", limit: null, offset: null, visibility: null },
      },
    },
  ];
}
