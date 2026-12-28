/** Mock handlers: Explore feed, Valorant agents, Freesound, URL inspection/import with progress, external tools. */
import type { ImportProgress, ImportResult, License, ToolStatus } from "../../bindings";
import { importWithOptions, whisperAvailable } from "./handlers-library";
import { inspectUrl, mockAgents, mockExploreFeed, mockFreesound, mockSources } from "./explore";
import { hashString, prng } from "./seed";
import type { MockState } from "./state";
import type { HandlerGroup } from "./types";

type ExploreCommands =
  | "get_explore_feed"
  | "get_valorant_agents"
  | "freesound_search"
  | "import_freesound"
  | "inspect_url"
  | "import_url"
  | "get_tool_status"
  | "install_ytdlp";

const FREESOUND_KEY_MISSING = "Freesound API key missing. Add it in Settings → Integrations";

function hasFreesoundKey(s: MockState): boolean {
  return Boolean(s.settings.integrations.freesoundApiKey?.trim());
}

/** Tool status as the core would report it. */
export function toolStatus(s: MockState): ToolStatus {
  const i = s.settings.integrations;
  const whisper = whisperAvailable(s);
  return {
    ytdlp: s.ytdlpInstalled
      ? { found: true, path: i.ytdlpPath ?? "C:\\Users\\you\\AppData\\Roaming\\com.sounder.app\\tools\\yt-dlp.exe", version: "2026.11.30", installable: true }
      : { found: false, path: null, version: null, installable: true },
    ffmpeg: { found: true, path: i.ffmpegPath ?? "C:\\Program Files\\ffmpeg\\bin\\ffmpeg.exe", version: "7.1", installable: false },
    whisper: whisper ? { found: true, path: i.whisperCliPath, version: "1.7.4", installable: false } : { found: false, path: i.whisperCliPath, version: null, installable: false },
  };
}

/** Explore feed, Freesound search/import, URL inspection/import and tool status handlers. */
export function exploreHandlers(s: MockState): HandlerGroup<ExploreCommands> {
  const progress = (p: ImportProgress) => s.emit("app://import-progress", p);

  return {
    get_explore_feed: async ({ refresh }) => {
      await s.sleep(refresh ? 500 : 80);
      return mockExploreFeed(s.now());
    },

    get_valorant_agents: async () => {
      await s.sleep(60);
      if (!s.settings.integrations.valorantApiEnabled) return mockAgents().map((a) => ({ ...a, iconUrl: null }));
      return mockAgents();
    },

    freesound_search: async ({ query, page }) => {
      if (!hasFreesoundKey(s)) throw new Error(FREESOUND_KEY_MISSING);
      if (!query.trim()) throw new Error("Type something to search Freesound");
      if (!Number.isInteger(page) || page < 1) throw new Error("Page must be 1 or more");
      await s.sleep(350);
      return mockFreesound(query, page);
    },

    import_freesound: async ({ hit, options }) => {
      if (!hasFreesoundKey(s)) throw new Error(FREESOUND_KEY_MISSING);
      const input = hit.pageUrl;
      progress({ input, stage: "downloading", fraction: 0, message: "Downloading HQ preview" });
      await s.sleep(400);
      progress({ input, stage: "analyzing", fraction: null, message: "Measuring loudness" });
      await s.sleep(200);
      const result = importWithOptions(
        s,
        input,
        hit.name,
        Math.max(100, Math.round(hit.durationS * 1000)),
        { ...options, sourceId: "freesound", sourceUrl: hit.pageUrl, license: hit.license, attribution: hit.attribution },
        { category: ["sfx"] },
      );
      progress({ input, stage: "done", fraction: 1, message: null });
      s.bumpLibrary();
      return result;
    },

    inspect_url: async ({ url }) => {
      await s.sleep(250);
      return inspectUrl(url, { ytdlpInstalled: s.ytdlpInstalled, freesoundKey: hasFreesoundKey(s), sources: mockSources() });
    },

    import_url: async ({ url, options }): Promise<ImportResult> => {
      progress({ input: url, stage: "resolving", fraction: null, message: "Resolving link" });
      let inspection;
      try {
        inspection = inspectUrl(url, { ytdlpInstalled: s.ytdlpInstalled, freesoundKey: hasFreesoundKey(s), sources: mockSources() });
      } catch (e) {
        const message = e instanceof Error ? e.message : String(e);
        progress({ input: url, stage: "failed", fraction: null, message });
        return { input: url, clip: null, error: message, warnings: [] };
      }
      await s.sleep(300);
      if (inspection.blockedReason || inspection.method === "unsupported") {
        const message = inspection.blockedReason ?? "This link can't be imported";
        progress({ input: url, stage: "failed", fraction: null, message });
        return { input: url, clip: null, error: message, warnings: [] };
      }
      for (let i = 1; i <= 5; i++) {
        await s.sleep(220);
        progress({ input: url, stage: "downloading", fraction: i / 5, message: inspection.method === "ytDlp" ? "yt-dlp: extracting audio" : null });
      }
      progress({ input: url, stage: "decoding", fraction: null, message: null });
      await s.sleep(250);
      progress({ input: url, stage: "analyzing", fraction: null, message: "Normalizing loudness" });
      await s.sleep(250);
      const transcribe = whisperAvailable(s);
      if (transcribe) {
        progress({ input: url, stage: "transcribing", fraction: null, message: "whisper.cpp" });
        await s.sleep(600);
      }
      const rand = prng(hashString(url));
      const license: License = options.license === "unknown" ? (inspection.method === "ytDlp" ? "personalUse" : "unknown") : options.license;
      const result = importWithOptions(
        s,
        url,
        inspection.title ?? "Imported clip",
        Math.round(600 + rand() * 6000),
        { ...options, sourceId: inspection.sourceId, sourceUrl: inspection.url, license },
        inspection.suggestedTags,
      );
      if (transcribe && result.clip) {
        const transcript = (inspection.title ?? "").toLowerCase();
        const stored = s.findClip(result.clip.id);
        s.replaceClip({ ...stored, transcript });
        result.clip.transcript = transcript;
      }
      progress({ input: url, stage: "done", fraction: 1, message: null });
      s.bumpLibrary();
      return result;
    },

    get_tool_status: () => toolStatus(s),

    install_ytdlp: async () => {
      await s.sleep(1500);
      s.ytdlpInstalled = true;
      s.toast("success", "yt-dlp installed");
      return toolStatus(s);
    },
  };
}
