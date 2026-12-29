/** Mock handlers: Valorant Wiki voice lines (list with library state, preview bytes, import with progress and cancel). */
import type { AgentVoiceLines, ValorantAgent, VoiceLineResult, VoiceLineStatus } from "../../bindings";
import { mockAgents } from "./explore";
import { addClip } from "./handlers-library";
import { toneWav } from "./media";
import { hashString } from "./seed";
import type { MockState } from "./state";
import type { HandlerGroup } from "./types";
import { WIKI_ERRORS, mockAgentVoiceLines, voiceLineAttribution, voiceLineMisleading, voiceLineSpeaker, voiceLineTags } from "./voiceLines";

type VoiceLineCommands = "get_agent_voice_lines" | "preview_voice_line" | "import_voice_lines" | "cancel_voice_line_import";

/** Downloads at a time, across every import call (the core's shared `MAX_PARALLEL_DOWNLOADS` semaphore). */
const PARALLEL = 2;

/** A counting semaphore: `acquire` waits for one of `slots`; `release` hands it to the next waiter. */
function limiter(slots: number): { acquire(): Promise<void>; release(): void } {
  let free = slots;
  const waiting: (() => void)[] = [];
  return {
    acquire() {
      if (free > 0) {
        free -= 1;
        return Promise.resolve();
      }
      return new Promise((resolve) => waiting.push(resolve));
    },
    release() {
      const next = waiting.shift();
      if (next) next();
      else free += 1;
    },
  };
}

function findAgent(agentId: string): ValorantAgent {
  const agent = mockAgents().find((a) => a.id === agentId);
  if (!agent) throw new Error(`Unknown agent: ${agentId}`);
  return agent;
}

function checkWiki(s: MockState): void {
  if (s.wikiFailure) throw new Error(WIKI_ERRORS[s.wikiFailure]);
}

/** Library clip per audio URL (the core's duplicate check). */
function clipByUrl(s: MockState): Map<string, string> {
  const out = new Map<string, string>();
  for (const c of s.clips) if (c.provenance?.sourceUrl) out.set(c.provenance.sourceUrl, c.id);
  return out;
}

function withLibraryState(s: MockState, page: AgentVoiceLines): AgentVoiceLines {
  const clips = clipByUrl(s);
  return { ...page, lines: page.lines.map((l) => ({ ...l, clipId: clips.get(l.audioUrl) ?? null })) };
}

const result = (lineId: string, status: VoiceLineStatus, clipId: string | null = null, error: string | null = null): VoiceLineResult => ({ lineId, status, clipId, error });

/** Voice-line handlers over the invented fixture in `./voiceLines`. */
export function voiceLineHandlers(s: MockState): HandlerGroup<VoiceLineCommands> {
  const downloads = limiter(PARALLEL);
  return {
    get_agent_voice_lines: async ({ agentId, refresh }) => {
      const agent = findAgent(agentId);
      await s.sleep(refresh ? 600 : 250);
      checkWiki(s);
      return withLibraryState(s, mockAgentVoiceLines(agent));
    },

    preview_voice_line: async ({ agentId, lineId }) => {
      const agent = findAgent(agentId);
      checkWiki(s);
      const line = mockAgentVoiceLines(agent).lines.find((l) => l.id === lineId);
      if (!line) throw new Error(`Can't use this voice line: ${lineId} is no longer on ${agent.name}'s quotes page.`);
      await s.sleep(150);
      const bytes = toneWav(320 + (hashString(lineId) % 500), 600);
      return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
    },

    import_voice_lines: async ({ agentId, lineIds }) => {
      const agent = findAgent(agentId);
      const ids = [...new Set(lineIds.map((id) => id.trim()).filter(Boolean))];
      if (ids.length === 0) throw new Error("Pick at least one voice line to add.");
      // The core reads the page it listed from its 30-minute cache, so a dropped connection
      // fails each download (below), not the call; a changed page or the kill-switch fail the call.
      if (s.wikiFailure !== "offline") checkWiki(s);
      const page = mockAgentVoiceLines(agent);
      const gen = s.voiceLineCancel;
      const results: VoiceLineResult[] = new Array(ids.length);
      const inFlight = new Set<string>();
      let done = 0;
      let next = 0;
      const finish = (i: number, r: VoiceLineResult) => {
        results[i] = r;
        done += 1;
        s.emit("app://voice-line-import", { agentId: agent.id, result: r, done, total: ids.length });
      };
      const worker = async () => {
        while (next < ids.length) {
          const i = next++;
          const id = ids[i]!;
          const line = page.lines.find((l) => l.id === id);
          if (!line) {
            finish(i, result(id, "failed", null, "This line is no longer on the wiki page. Refresh the list."));
            continue;
          }
          if (s.voiceLineCancel !== gen) {
            finish(i, result(id, "cancelled"));
            continue;
          }
          await downloads.acquire();
          try {
            if (s.voiceLineCancel !== gen) {
              finish(i, result(id, "cancelled"));
              continue;
            }
            const existing = clipByUrl(s).get(line.audioUrl);
            if (existing || inFlight.has(line.audioUrl)) {
              finish(i, result(id, "skipped", existing ?? null, existing ? null : "Already being added."));
              continue;
            }
            inFlight.add(line.audioUrl);
            await s.voiceLineDownload();
            inFlight.delete(line.audioUrl);
          } finally {
            downloads.release();
          }
          if (s.voiceLineCancel !== gen) {
            finish(i, result(id, "cancelled"));
            continue;
          }
          const failure = s.wikiFailure === "offline" ? WIKI_ERRORS.offline : s.voiceLineFailures.get(id);
          if (failure) {
            finish(i, result(id, "failed", null, failure));
            continue;
          }
          const speaker = voiceLineSpeaker(agent, line, mockAgents());
          const clip = addClip(s, {
            name: line.name,
            durationMs: 900 + (hashString(id) % 2400),
            tags: voiceLineTags(speaker, line),
            transcript: line.transcript,
            misleading: voiceLineMisleading(agent, line),
            emoji: "🎙️",
            provenance: {
              sourceId: "valorant-wiki",
              sourceUrl: line.audioUrl,
              license: "personalUse",
              attribution: voiceLineAttribution(speaker, line, page.pageUrl),
              importedAt: s.now(),
            },
          });
          s.bumpLibrary();
          finish(i, result(id, "imported", clip.id));
        }
      };
      await Promise.all(Array.from({ length: Math.min(PARALLEL, ids.length) }, worker));
      const count = (status: VoiceLineStatus) => results.filter((r) => r.status === status).length;
      return {
        agentId: agent.id,
        results,
        imported: count("imported"),
        skipped: count("skipped"),
        failed: count("failed"),
        cancelled: count("cancelled") > 0,
      };
    },

    cancel_voice_line_import: () => {
      s.cancelVoiceLines();
      return null;
    },
  };
}
