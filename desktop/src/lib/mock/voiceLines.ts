/**
 * Invented Valorant Wiki voice lines for the mock backend. Every transcript and file name here is
 * made up ("Demo …"): the mock never ships real wiki transcripts or audio.
 */
import type { AgentVoiceLines, Facet, ValorantAgent, VoiceLine } from "../../bindings";

/** The allowlisted audio prefix the core accepts (`static.wikia.nocookie.net/valorant/`). */
export const WIKI_AUDIO_PREFIX = "https://static.wikia.nocookie.net/valorant/";

/** Agents the mock wiki has no quotes page for (newest agent: an empty list, like the real core). */
export const AGENTS_WITHOUT_LINES = ["hush"];

/** Errors the core reports, by failure (their starts are what the panel keys its states on). */
export const WIKI_ERRORS = {
  offline: "Couldn't reach the Valorant Wiki (connection refused). Check your connection and try again.",
  changed: "The Valorant Wiki page changed and Sounder can't read it right now (the Jett/Quotes page has 40 audio players but none Sounder can read).",
  disabled: "Valorant Wiki (Fandom) – Voice lines is switched off in Sounder's source list (kill-switch), so voice lines can't be listed or imported right now.",
} as const;

/** A simulated wiki failure (tests). */
export type WikiFailure = keyof typeof WIKI_ERRORS;

/** What the core says before the first import (`rights_notice` for a personal-use Valorant source). */
export const MOCK_RIGHTS_NOTICE =
  "Personal use only. Sounder doesn't host this audio — it's downloaded from Valorant Wiki (Fandom) – Voice lines straight to your PC. " +
  "By importing you confirm that the clip is for your personal use and that you have the right to use it. Valorant audio is © Riot Games. " +
  'Riot\'s "Legal Jibber Jabber" fan-content policy allows free, non-commercial fan use only — don\'t sell or redistribute it.';

/**
 * (section path, line type, transcripts, speaker) of the invented page; `null` transcripts have
 * none on the "wiki". `speaker` is another agent replying in an interaction (the core's
 * `speakerId`, `null` on that agent's own page).
 */
type Template = [section: string[], lineType: string | null, transcripts: (string | null)[], speaker?: string];

function templates(ultimate: string, ability: string): Template[] {
  return [
    [["Agent Selection"], "select-lock-in", ["Demo lock-in line."]],
    [["Abilities", ability], "ability-callout", ["Demo ability callout.", "Demo ability callout, second version."]],
    [["Abilities", ultimate, "Friendly Cast"], "ultimate", ["Demo ultimate line: here it comes."]],
    [["Abilities", ultimate, "Enemy Cast"], "ultimate-enemy", ["Demo warning the other team hears."]],
    [["Kills"], "kill", ["Demo kill line one.", "Demo kill line two.", "Demo kill line three, a longer one that wraps onto a second row when the window is narrow."]],
    [["Spike", "Planted"], "spike", ["Demo spike planted line."]],
    [["Spike", "Defused"], "spike", ["Demo spike defused line."]],
    [["Buy Phase"], "round-start", ["Demo buy phase line.", "Demo buy phase line."]],
    [["Interactions", "Sage"], "agent-interaction", ["Demo reply from Sage."], "sage"],
    [["Other lines"], null, [null]],
  ];
}

function fileKey(name: string): string {
  return name.replace(/[^A-Za-z0-9]/g, "");
}

/** The invented quotes page of `agent` (no `clipId`s; the handler adds them). */
export function mockAgentVoiceLines(agent: ValorantAgent): AgentVoiceLines {
  const title = agent.id === "kay-o" ? "KAYO" : agent.name.replace(/[^A-Za-z0-9 '.-]/g, "");
  const pageUrl = `https://valorant.fandom.com/wiki/${title.replace(/ /g, "_")}/Quotes`;
  const base: AgentVoiceLines = { agentId: agent.id, agentName: agent.name, pageUrl, lines: [], rightsNotice: MOCK_RIGHTS_NOTICE };
  if (AGENTS_WITHOUT_LINES.includes(agent.id)) return base;
  const ultimate = agent.abilities.find((a) => a.slot.toLowerCase() === "ultimate")?.name ?? "Ultimate";
  const ability = agent.abilities.find((a) => a.slot.toLowerCase() !== "ultimate")?.name ?? "Signature";
  const prefix = fileKey(title);
  const lines: VoiceLine[] = [];
  for (const [section, lineType, transcripts, speaker] of templates(ultimate, ability)) {
    const seen = new Map<string, number>();
    transcripts.forEach((transcript, i) => {
      const id = `${prefix}Demo${fileKey(section.join(""))}${i + 1}.ogg`;
      const takes = transcript ? transcripts.filter((t) => t === transcript).length : 1;
      const take = takes > 1 ? (seen.get(transcript!) ?? 0) + 1 : null;
      if (transcript) seen.set(transcript, take ?? 1);
      const fallback = `${section.at(-1)} – ${title} Demo ${i + 1}`;
      lines.push({
        id,
        name: transcript ? (take ? `${transcript} (take ${take})` : transcript) : fallback,
        transcript,
        section,
        lineType,
        audioUrl: `${WIKI_AUDIO_PREFIX}images/0/0${lines.length % 10}/${id}/revision/latest`,
        filePageUrl: `https://valorant.fandom.com/wiki/File:${id}`,
        take,
        speakerId: speaker && speaker !== agent.id ? speaker : null,
        clipId: null,
      });
    });
  }
  return { ...base, lines };
}

/** The agent whose voice `line` is: its `speakerId` when that's a known agent, else the page's agent (the core's `speaker`). */
export function voiceLineSpeaker(agent: ValorantAgent, line: VoiceLine, agents: readonly ValorantAgent[]): ValorantAgent {
  return (line.speakerId && line.speakerId !== agent.id && agents.find((a) => a.id === line.speakerId)) || agent;
}

/** Tags the core gives an imported line (`voice_line_tags`; `agent` is the speaker). */
export function voiceLineTags(agent: ValorantAgent, line: VoiceLine): Partial<Record<Facet, string[]>> {
  const tags: Partial<Record<Facet, string[]>> = { category: ["valorant"], agent: [agent.id] };
  if (["duelist", "initiator", "controller", "sentinel"].includes(agent.role)) tags.role = [agent.role];
  if (line.lineType) tags.lineType = [line.lineType];
  tags.language = ["en"];
  return tags;
}

/**
 * Does `line` of `agent`'s page sound like a real game callout (spike, pings)? The core's
 * `voice_line_misleading`: a top-level heading that is the agent's own name (Killjoy's page) is Pings.
 */
export function voiceLineMisleading(agent: ValorantAgent, line: VoiceLine): boolean {
  const words = (s: string) => s.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean).join(" ");
  const top = line.section[0];
  const ownName = top !== undefined && words(top) !== "" && words(top) === words(agent.name);
  return line.lineType === "spike" || ownName || line.section.some((s) => /\b(ping|pings|spotted)\b/i.test(s));
}

/** Credits line the core stores with an imported line (`voice_line_attribution`; `agent` is the speaker). */
export function voiceLineAttribution(agent: ValorantAgent, line: VoiceLine, pageUrl: string): string {
  return `${agent.name} voice line. VALORANT © Riot Games. From the Valorant Wiki (${line.filePageUrl ?? pageUrl}); personal use only.`;
}
