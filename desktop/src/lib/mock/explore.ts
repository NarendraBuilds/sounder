/** Mock content: source registry, trending feed, Valorant agents, Freesound results, URL inspection. */
import type { ExploreFeed, Facet, FreesoundHit, FreesoundPage, License, SourceInfo, TrendingItem, UrlImportMethod, UrlInspection, ValorantAgent } from "../../bindings";
import { bundledAgents } from "../valorant";
import { toneWavDataUrl } from "./media";
import { hashString, prng } from "./seed";

/** Rights reminder shown before personal-use downloads (PRD FR-7.3). */
export const RIGHTS_NOTICE =
  "Only import audio you have the right to use. Downloads from this site are for your personal use: " +
  "Sounder never re-hosts or shares them, and you are responsible for following the site's terms.";

/** The source registry (`sources.yaml`). */
export function mockSources(): SourceInfo[] {
  const s = (p: Partial<SourceInfo> & Pick<SourceInfo, "id" | "name" | "url" | "mode" | "license">): SourceInfo => ({
    description: "",
    tosUrl: null,
    verifiedAt: "2026-12-01",
    enabled: true,
    notes: null,
    defaultTags: {},
    ...p,
  });
  return [
    s({
      id: "myinstants",
      name: "Myinstants",
      url: "https://www.myinstants.com",
      description: "Huge collection of meme sound buttons.",
      mode: "urlImport",
      license: "personalUse",
      tosUrl: "https://www.myinstants.com/en/terms_of_use/",
      defaultTags: { category: ["memes"] },
    }),
    s({
      id: "freesound",
      name: "Freesound",
      url: "https://freesound.org",
      description: "Creative-Commons sound effects with an official API.",
      mode: "api",
      license: "ccBy",
      tosUrl: "https://freesound.org/help/tos_web/",
      notes: "Needs a free API key. Attribution is stored with every clip.",
      defaultTags: { category: ["sfx"] },
    }),
    s({
      id: "pixabay",
      name: "Pixabay Sound Effects",
      url: "https://pixabay.com/sound-effects/",
      description: "Royalty-free SFX under the Pixabay Content License.",
      mode: "urlImport",
      license: "pixabay",
      tosUrl: "https://pixabay.com/service/terms/",
      defaultTags: { category: ["sfx"] },
    }),
    s({
      id: "youtube",
      name: "YouTube",
      url: "https://www.youtube.com",
      description: "Import audio from a video URL via yt-dlp (max 60 s).",
      mode: "urlImport",
      license: "personalUse",
      tosUrl: "https://www.youtube.com/t/terms",
    }),
    s({
      id: "tiktok",
      name: "TikTok",
      url: "https://www.tiktok.com",
      description: "Trending sounds via yt-dlp.",
      mode: "urlImport",
      license: "personalUse",
      tosUrl: "https://www.tiktok.com/legal/terms-of-service",
      defaultTags: { category: ["memes"], era: ["trending"] },
    }),
    s({
      id: "instagram",
      name: "Instagram Reels",
      url: "https://www.instagram.com",
      description: "Reel audio via yt-dlp.",
      mode: "urlImport",
      license: "personalUse",
      tosUrl: "https://help.instagram.com/581066165581870",
    }),
    s({
      id: "reddit",
      name: "Reddit",
      url: "https://www.reddit.com",
      description: "Video posts via yt-dlp.",
      mode: "urlImport",
      license: "personalUse",
      tosUrl: "https://www.redditinc.com/policies/user-agreement",
    }),
    s({
      id: "valorant-wiki",
      name: "Valorant Wiki (Fandom) – Voice lines",
      url: "https://valorant.fandom.com/wiki/Category:Voice_lines",
      description: "Per-agent voice lines with transcripts. Browse and add them in Explore → VALORANT agents.",
      mode: "urlImport",
      license: "personalUse",
      tosUrl: "https://www.fandom.com/terms-of-use",
      notes: "Audio is © Riot Games; personal, non-commercial use only. Sounder never re-hosts it.",
      defaultTags: { category: ["valorant"] },
    }),
    s({
      id: "101soundboards",
      name: "101soundboards",
      url: "https://www.101soundboards.com",
      description: "Disabled: terms forbid automated downloads.",
      mode: "unsupported",
      license: "unknown",
      enabled: false,
      notes: "Turned off via the remote kill-switch.",
    }),
  ];
}

const T = (id: string, title: string, sourceId: string, url: string, tags: Partial<Record<Facet, string[]>>, trendPeriod: string, emoji: string, description: string | null): TrendingItem => ({
  id,
  title,
  sourceId,
  url,
  tags,
  trendPeriod,
  description,
  emoji,
});

/** Curated trending feed (links + metadata only). */
export function mockTrending(): TrendingItem[] {
  return [
    T("tr_1", "Chill Guy Theme", "tiktok", "https://www.tiktok.com/music/chill-guy-7400000000000000000", { category: ["memes"], memeType: ["music-sting"], mood: ["wholesome"], era: ["trending"] }, "2026-W52", "😌", "Everywhere on TikTok this week."),
    T("tr_2", "Moye Moye (remix)", "instagram", "https://www.instagram.com/reel/C0moyemoye/", { category: ["memes"], memeType: ["fail-sad", "regional-desi"], language: ["hi"], era: ["trending"] }, "2026-W52", "🥲", "Desi fail anthem, new remix."),
    T("tr_3", "Metal Pipe Falling", "myinstants", "https://www.myinstants.com/en/instant/metal-pipe-falling-sound-effect/", { category: ["memes"], memeType: ["reaction"], mood: ["funny"] }, "classic", "🔩", "The clang heard round the world."),
    T("tr_4", "Spinning Cat \"OIIA\"", "youtube", "https://www.youtube.com/watch?v=oiiaoiiaoiia", { category: ["memes"], memeType: ["confusion-absurd"], era: ["trending"] }, "2026-W51", "🐈", "OIIA OIIA."),
    T("tr_5", "Vine Boom (clean)", "myinstants", "https://www.myinstants.com/en/instant/vine-boom-sound-70972/", { category: ["memes"], memeType: ["reaction", "vine-classic"] }, "classic", "💥", null),
    T("tr_6", "Sad Hamster Violin", "tiktok", "https://www.tiktok.com/music/sad-hamster-7300000000000000000", { category: ["memes"], memeType: ["fail-sad"], mood: ["sad"] }, "2026-W50", "🐹", "Peak sad-boi energy."),
    T("tr_7", "Brazilian Phonk Drop", "youtube", "https://www.youtube.com/watch?v=phonkdrop123", { category: ["memes"], memeType: ["music-sting"], language: ["pt-br"], mood: ["hype"] }, "2026-W52", "🎵", "For your edits and clutches."),
    T("tr_8", "Raze Ult (enemy)", "valorant-wiki", "https://valorant.fandom.com/wiki/Raze/Quotes", { category: ["valorant"], agent: ["raze"], role: ["duelist"], lineType: ["ultimate-enemy"] }, "classic", "🚀", "\"Fire in the hole!\" and friends."),
    T("tr_9", "Wrong Answer Buzzer", "pixabay", "https://pixabay.com/sound-effects/wrong-buzzer-6268/", { category: ["sfx"], mood: ["funny"] }, "classic", "❌", "Royalty-free buzzer."),
    T("tr_10", "\"Bro thinks he's him\"", "reddit", "https://www.reddit.com/r/memes/comments/abc123/bro_thinks_hes_him/", { category: ["memes"], memeType: ["taunt-roast", "tts-brainrot"], era: ["trending"] }, "2026-W52", "🤨", "The roast of the week."),
  ];
}

/** Explore feed snapshot. */
export function mockExploreFeed(now: number): ExploreFeed {
  return {
    updatedAt: new Date(now).toISOString().slice(0, 10),
    trending: mockTrending(),
    sources: mockSources(),
    offline: false,
  };
}

const ABILITIES: Record<string, [string, string][]> = {
  jett: [["Ability1", "Updraft"], ["Ability2", "Tailwind"], ["Grenade", "Cloudburst"], ["Ultimate", "Blade Storm"]],
  phoenix: [["Ability1", "Curveball"], ["Ability2", "Hot Hands"], ["Grenade", "Blaze"], ["Ultimate", "Run It Back"]],
  sova: [["Ability1", "Owl Drone"], ["Ability2", "Shock Bolt"], ["Grenade", "Recon Bolt"], ["Ultimate", "Hunter's Fury"]],
  sage: [["Ability1", "Slow Orb"], ["Ability2", "Healing Orb"], ["Grenade", "Barrier Orb"], ["Ultimate", "Resurrection"]],
  raze: [["Ability1", "Blast Pack"], ["Ability2", "Paint Shells"], ["Grenade", "Boom Bot"], ["Ultimate", "Showstopper"]],
  omen: [["Ability1", "Shrouded Step"], ["Ability2", "Paranoia"], ["Grenade", "Dark Cover"], ["Ultimate", "From the Shadows"]],
  brimstone: [["Ability1", "Stim Beacon"], ["Ability2", "Incendiary"], ["Grenade", "Sky Smoke"], ["Ultimate", "Orbital Strike"]],
  killjoy: [["Ability1", "Nanoswarm"], ["Ability2", "Alarmbot"], ["Grenade", "Turret"], ["Ultimate", "Lockdown"]],
  reyna: [["Ability1", "Devour"], ["Ability2", "Dismiss"], ["Grenade", "Leer"], ["Ultimate", "Empress"]],
  "kay-o": [["Ability1", "FRAG/ment"], ["Ability2", "FLASH/drive"], ["Grenade", "ZERO/point"], ["Ultimate", "NULL/cmd"]],
};

/** Bundled Valorant agents with abilities for a few of them. */
export function mockAgents(): ValorantAgent[] {
  return bundledAgents().map((a) => ({
    ...a,
    abilities: (ABILITIES[a.id] ?? []).map(([slot, name]) => ({ slot, name })),
  }));
}

const FS_USERS = ["InspectorJ", "kaonaya", "qubodup", "Robinhood76", "LittleRobotSoundFactory", "Breviceps", "ProjectsU012", "SoundsExciting"];
const FS_LICENSES: [License, string][] = [
  ["cc0", "https://creativecommons.org/publicdomain/zero/1.0/"],
  ["ccBy", "https://creativecommons.org/licenses/by/4.0/"],
  ["ccByNc", "https://creativecommons.org/licenses/by-nc/4.0/"],
];
const FS_SUFFIXES = ["", " (short)", " – close", " 01", " loop", " hit", " stinger", " – distant", " soft", " heavy"];

const previewCache = new Map<number, string>();
function previewFor(freq: number): string {
  const key = Math.round(freq / 40) * 40;
  let url = previewCache.get(key);
  if (!url) {
    url = toneWavDataUrl(key);
    previewCache.set(key, url);
  }
  return url;
}

/** Freesound search results (30 per page, 1-based pages). */
export function mockFreesound(query: string, page: number): FreesoundPage {
  const q = query.trim();
  const rand = prng(hashString(`fs:${q.toLowerCase()}`));
  const count = 12 + Math.floor(rand() * 140);
  const perPage = 30;
  const p = Math.max(1, Math.floor(page));
  const start = (p - 1) * perPage;
  const hits: FreesoundHit[] = [];
  for (let i = start; i < Math.min(count, start + perPage); i++) {
    const r = prng(hashString(`fs:${q}:${i}`));
    const id = 100000 + (hashString(`${q}:${i}`) % 800000);
    const user = FS_USERS[Math.floor(r() * FS_USERS.length)]!;
    const [license, licenseUrl] = FS_LICENSES[Math.floor(r() * FS_LICENSES.length)]!;
    const name = `${q.charAt(0).toUpperCase()}${q.slice(1)}${FS_SUFFIXES[i % FS_SUFFIXES.length]}`;
    const durationS = Math.round((0.3 + r() * 9) * 100) / 100;
    const licenseLabel = license === "cc0" ? "CC0 1.0" : license === "ccBy" ? "CC-BY 4.0" : "CC-BY-NC 4.0";
    hits.push({
      id,
      name,
      username: user,
      durationS,
      license,
      licenseUrl,
      previewUrl: previewFor(220 + r() * 660),
      pageUrl: `https://freesound.org/people/${user}/sounds/${id}/`,
      tags: [q.toLowerCase().split(/\s+/)[0] ?? "sound", ["impact", "funny", "foley", "game", "ui"][Math.floor(r() * 5)]!],
      attribution: `"${name}" by ${user} (freesound.org/s/${id}) — ${licenseLabel}`,
    });
  }
  return { count, page: p, hits };
}

const YTDLP_HOSTS: Record<string, string> = {
  "youtube.com": "youtube",
  "youtu.be": "youtube",
  "music.youtube.com": "youtube",
  "tiktok.com": "tiktok",
  "vm.tiktok.com": "tiktok",
  "instagram.com": "instagram",
  "reddit.com": "reddit",
  "v.redd.it": "reddit",
};

const AUDIO_EXT = /\.(mp3|wav|ogg|flac|m4a|aac|opus)$/i;

function hostOf(u: URL): string {
  return u.hostname.replace(/^www\./, "").toLowerCase();
}

function titleFromUrl(u: URL): string | null {
  const segs = u.pathname.split("/").filter(Boolean);
  const last = segs.reverse().find((s) => !/^(en|instant|watch|reel|music|comments|sounds|sound-effects|people|wiki)$/i.test(s));
  if (u.searchParams.get("v")) return `YouTube video ${u.searchParams.get("v")}`;
  if (!last) return null;
  const clean = decodeURIComponent(last)
    .replace(AUDIO_EXT, "")
    .replace(/[-_]+/g, " ")
    .replace(/\b\d{4,}\b/g, "")
    .replace(/\s+/g, " ")
    .trim();
  if (!clean) return null;
  return clean.replace(/\b\w/g, (c) => c.toUpperCase());
}

/** Keyword auto-tagging (a tiny version of PRD §8.3 heuristics). */
export function autoTags(text: string): Partial<Record<Facet, string[]>> {
  const t = text.toLowerCase();
  const tags: Partial<Record<Facet, string[]>> = {};
  const add = (f: Facet, v: string) => {
    const list = (tags[f] ??= []);
    if (!list.includes(v)) list.push(v);
  };
  const rules: [RegExp, Facet, string][] = [
    [/boom|bruh|pipe|wow|huh/, "memeType", "reaction"],
    [/sad|violin|fail|moye|wasted/, "memeType", "fail-sad"],
    [/airhorn|lets ?go|sheesh|hype|siuu/, "memeType", "hype-victory"],
    [/damage|skill issue|roast|thinks he/, "memeType", "taunt-roast"],
    [/phonk|rizz|music|theme/, "memeType", "music-sting"],
    [/scream|scare|jumpscare/, "memeType", "scare"],
    [/anime|nani|ara/, "memeType", "anime"],
    [/vine/, "memeType", "vine-classic"],
    [/bass ?boost|earrape|ear rape/, "memeType", "bass-boosted"],
    [/cat|oiia|bing/, "memeType", "confusion-absurd"],
    [/funny|lol|meme/, "mood", "funny"],
    [/hype|lets ?go/, "mood", "hype"],
    [/sad|cry/, "mood", "sad"],
    [/valorant|spike|ult|ace/, "category", "valorant"],
    [/spike/, "lineType", "spike"],
    [/ult/, "lineType", "ultimate"],
    [/buzzer|ding|applause|drum|whoosh|click|explosion/, "category", "sfx"],
  ];
  for (const [re, f, v] of rules) if (re.test(t)) add(f, v);
  for (const agent of bundledAgents()) {
    if (new RegExp(`\\b${agent.name.toLowerCase().replace("/", ".?")}\\b`).test(t)) {
      add("category", "valorant");
      add("agent", agent.id);
      add("role", agent.role);
    }
  }
  if (tags.memeType && !tags.category) add("category", "memes");
  return tags;
}

/** Context the URL inspector needs from the backend. */
export interface InspectContext {
  ytdlpInstalled: boolean;
  freesoundKey: boolean;
  sources: SourceInfo[];
}

/** Classify a URL the way `ContentService::inspect_url` does. Throws on malformed URLs. */
export function inspectUrl(raw: string, ctx: InspectContext): UrlInspection {
  let u: URL;
  try {
    u = new URL(raw.trim());
  } catch {
    throw new Error("That doesn't look like a URL. Paste a full link starting with https://");
  }
  if (u.protocol !== "https:" && u.protocol !== "http:") throw new Error("Only http(s) links can be imported");
  const host = hostOf(u);
  const title = titleFromUrl(u);
  let method: UrlImportMethod = "unsupported";
  let sourceId = "url";
  let blockedReason: string | null = null;

  const disabled = ctx.sources.find((s) => !s.enabled && host.endsWith(hostOf(new URL(s.url))));
  const ytdlpSource = Object.entries(YTDLP_HOSTS).find(([h]) => host === h || host.endsWith(`.${h}`));
  if (disabled) {
    sourceId = disabled.id;
    blockedReason = `${disabled.name} is disabled in the source registry (${disabled.notes ?? "terms of service"}).`;
  } else if (host.endsWith("myinstants.com")) {
    method = "myinstants";
    sourceId = "myinstants";
  } else if (host.endsWith("freesound.org")) {
    method = "freesound";
    sourceId = "freesound";
    if (!ctx.freesoundKey) blockedReason = "Add a Freesound API key in Settings → Integrations to import from Freesound.";
  } else if (ytdlpSource) {
    method = "ytDlp";
    sourceId = ytdlpSource[1];
    if (!ctx.ytdlpInstalled) blockedReason = "yt-dlp isn't installed. Install it from Explore → Tools (one click).";
  } else if (AUDIO_EXT.test(u.pathname)) {
    method = "direct";
    sourceId = host.endsWith("pixabay.com") ? "pixabay" : host.includes("fandom") ? "valorant-wiki" : "url";
    if (/\.opus$/i.test(u.pathname)) blockedReason = "Opus files can't be decoded yet. Use an MP3/OGG/WAV link.";
  } else if (host.endsWith("pixabay.com")) {
    method = "direct";
    sourceId = "pixabay";
  } else {
    blockedReason = "Sounder can't import from this site. Try a direct link to an audio file.";
  }
  const source = ctx.sources.find((s) => s.id === sourceId);
  const suggested = { ...(source?.defaultTags ?? {}) };
  const auto = autoTags(`${title ?? ""} ${u.pathname}`);
  for (const [f, vals] of Object.entries(auto) as [Facet, string[]][]) {
    suggested[f] = [...new Set([...(suggested[f] ?? []), ...vals])];
  }
  return { url: u.toString(), sourceId, title, method, blockedReason, rightsNotice: RIGHTS_NOTICE, suggestedTags: suggested };
}
