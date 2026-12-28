/** VALORANT agents grouped by role; picking one jumps to the Library filtered to that agent. */
import { useEffect, useState } from "react";
import type { ValorantAgent } from "../../bindings";
import { api } from "../../lib/api";
import { emptyQuery } from "../../lib/facets";
import { groupAgentsByRole } from "../../lib/valorant";
import { useApp } from "../../store/app";
import { useData } from "../../store/data";
import { useLibrary } from "../../store/library";
import { run } from "../../store/run";
import { useUi } from "../../store/ui";

/** Show the Library filtered to one agent's clips. */
export function showAgentInLibrary(agentId: string): void {
  useLibrary.getState().setQuery({ facets: { category: ["valorant"], agent: [agentId] } });
  useUi.getState().setView("library");
}

function AgentCard({ agent, count }: { agent: ValorantAgent; count: number }) {
  const [iconFailed, setIconFailed] = useState(false);
  const abilities = agent.abilities.map((a) => a.name).join(", ");
  return (
    <li>
      <button type="button" className={`agent-card${count ? "" : " empty"}`} aria-label={`Show ${agent.name} clips (${count})`} title={abilities || undefined} onClick={() => showAgentInLibrary(agent.id)}>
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

/** VALORANT agents grid with clip counts; opens the library filtered by agent. */
export function AgentsBrowser() {
  const agents = useData((s) => s.agents);
  const apiEnabled = useData((s) => s.agents.some((a) => a.iconUrl));
  const version = useApp((s) => s.state?.libraryVersion);
  const [counts, setCounts] = useState<Record<string, number>>({});

  useEffect(() => {
    let live = true;
    void run(api.queryClips({ ...emptyQuery(), facets: { category: ["valorant"] }, limit: 0 }), { silent: true }).then((page) => {
      if (live && page) setCounts(page.facetCounts.agent ?? {});
    });
    return () => {
      live = false;
    };
  }, [version]);

  return (
    <div className="agents">
      {groupAgentsByRole(agents).map((g) => (
        <section key={g.role} aria-label={`${g.label} agents`}>
          <h3>
            <span aria-hidden="true">{g.emoji}</span> {g.label}
          </h3>
          <ul className="agent-grid">
            {g.agents.map((a) => (
              <AgentCard key={a.id} agent={a} count={counts[a.id] ?? 0} />
            ))}
          </ul>
        </section>
      ))}
      <p className="hint">
        {apiEnabled ? "Agent icons and abilities from valorant-api.com (unofficial, not affiliated with Riot Games)." : "Using the bundled agent list. Enable valorant-api.com in Settings → Integrations for icons."} VALORANT is a trademark of Riot Games, Inc.
      </p>
    </div>
  );
}
