/** VALORANT agents grouped by role; picking one opens its Valorant Wiki voice lines. */
import { useEffect, useRef, useState } from "react";
import type { ValorantAgent } from "../../bindings";
import { api } from "../../lib/api";
import { emptyQuery } from "../../lib/facets";
import { groupAgentsByRole } from "../../lib/valorant";
import { useApp } from "../../store/app";
import { useData } from "../../store/data";
import { useLibrary } from "../../store/library";
import { run } from "../../store/run";
import { useUi } from "../../store/ui";
import { useVoiceLineImports } from "../../store/voiceLines";
import { AgentVoiceLines, VoiceLineJobProgress, focusLost } from "./AgentVoiceLines";

/** Show the Library filtered to one agent's clips. */
export function showAgentInLibrary(agentId: string): void {
  useLibrary.getState().setQuery({ facets: { category: ["valorant"], agent: [agentId] } });
  useUi.getState().setView("library");
}

/** Focus the card of `agentId` in `grid`. */
function focusAgentCard(grid: HTMLElement | null, agentId: string): void {
  const cards = grid?.querySelectorAll<HTMLElement>("[data-agent-id]") ?? [];
  Array.from(cards)
    .find((el) => el.dataset.agentId === agentId)
    ?.focus();
}

function AgentCard({ agent, count, onOpen }: { agent: ValorantAgent; count: number; onOpen(): void }) {
  const [iconFailed, setIconFailed] = useState(false);
  const abilities = agent.abilities.map((a) => a.name).join(", ");
  return (
    <li>
      <button
        type="button"
        className={`agent-card${count ? "" : " empty"}`}
        data-agent-id={agent.id}
        aria-label={`${agent.name} voice lines (${count} in library)`}
        title={abilities || undefined}
        onClick={onOpen}
      >
        {agent.iconUrl && !iconFailed ? (
          <img src={agent.iconUrl} alt="" width={40} height={40} loading="lazy" onError={() => setIconFailed(true)} />
        ) : (
          <span className="agent-initial" aria-hidden="true">
            {agent.name.slice(0, 1)}
          </span>
        )}
        <span className="agent-name">{agent.name}</span>
        <span className="count">{count}</span>
      </button>
    </li>
  );
}

/** VALORANT agents grid with clip counts; a card opens that agent's voice lines. */
export function AgentsBrowser() {
  const agents = useData((s) => s.agents);
  const apiEnabled = useData((s) => s.agents.some((a) => a.iconUrl));
  const version = useApp((s) => s.state?.libraryVersion);
  const openId = useUi((s) => s.voiceLinesAgentId);
  const openAgent = useUi((s) => s.openAgentVoiceLines);
  const [counts, setCounts] = useState<Record<string, number>>({});
  const gridRef = useRef<HTMLDivElement>(null);
  const returnTo = useRef<string | null>(null);
  const open = openId ? agents.find((a) => a.id === openId) : undefined;

  useEffect(() => {
    let live = true;
    void run(api.queryClips({ ...emptyQuery(), facets: { category: ["valorant"] }, limit: 0 }), { silent: true }).then((page) => {
      if (live && page) setCounts(page.facetCounts.agent ?? {});
    });
    return () => {
      live = false;
    };
  }, [version]);

  // Back from a panel: put focus on the agent's card again.
  useEffect(() => {
    if (open || !returnTo.current) return;
    const id = returnTo.current;
    returnTo.current = null;
    focusAgentCard(gridRef.current, id);
  }, [open]);

  // A bulk add ended (or was cancelled here) and the grid's Cancel button took the focus with it:
  // put it on the card of the agent whose lines were being added.
  const jobAgentId = useVoiceLineImports((s) => s.job?.agentId ?? null);
  const lastJobAgentId = useRef(jobAgentId);
  useEffect(() => {
    const ended = lastJobAgentId.current;
    lastJobAgentId.current = jobAgentId;
    if (openId || jobAgentId || !ended || !focusLost()) return;
    focusAgentCard(gridRef.current, ended);
  }, [jobAgentId, openId]);

  if (open) {
    return (
      <AgentVoiceLines
        key={open.id}
        agent={open}
        libraryCount={counts[open.id] ?? 0}
        onBack={() => {
          returnTo.current = open.id;
          openAgent(null);
        }}
        onShowInLibrary={() => showAgentInLibrary(open.id)}
      />
    );
  }

  return (
    <div className="agents" ref={gridRef}>
      <p className="hint">Pick an agent to browse, preview and add their voice lines from the Valorant Wiki.</p>
      <VoiceLineJobProgress />
      {groupAgentsByRole(agents).map((g) => (
        <section key={g.role} aria-label={`${g.label} agents`}>
          <h3>
            <span aria-hidden="true">{g.emoji}</span> {g.label}
          </h3>
          <ul className="agent-grid">
            {g.agents.map((a) => (
              <AgentCard key={a.id} agent={a} count={counts[a.id] ?? 0} onOpen={() => openAgent(a.id)} />
            ))}
          </ul>
        </section>
      ))}
      <p className="hint">
        {apiEnabled ? "Agent icons and abilities from valorant-api.com (unofficial, not affiliated with Riot Games)." : "Using the bundled agent list. Enable valorant-api.com in Settings → Integrations for icons."} Voice lines come from
        the Valorant Wiki (Fandom) and are © Riot Games, for personal use only. VALORANT is a trademark of Riot Games, Inc.
      </p>
    </div>
  );
}
