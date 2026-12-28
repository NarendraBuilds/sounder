/**
 * Filters above the grid: category tabs, the meme-type row (category = Memes) and the Valorant
 * agent picker grouped by role with line-type chips (category = Valorant).
 */
import { useMemo } from "react";
import type { Facet, FacetDef } from "../../bindings";
import { Chip } from "../../components/Chip";
import { facetDef, NO_VALUES } from "../../lib/facets";
import { groupAgentsByRole } from "../../lib/valorant";
import { useData } from "../../store/data";
import { useLibrary } from "../../store/library";
import { facetOptions } from "./facetOptions";

function ChipRow({ def, label, size = "md" }: { def: FacetDef; label: string; size?: "sm" | "md" | "lg" }) {
  const page = useLibrary((s) => s.page);
  const selected = useLibrary((s) => s.query.facets[def.facet]);
  const toggle = useLibrary((s) => s.toggleFacet);
  const options = facetOptions(def, page, selected);
  return (
    <div className="chip-row" role="group" aria-label={label}>
      <span className="chip-row-label">{label}</span>
      <div className="chip-row-chips">
        {options.map((o) => (
          <Chip
            key={o.id}
            size={size}
            label={o.label}
            emoji={o.emoji}
            count={o.count}
            selected={o.selected}
            title={o.description ?? undefined}
            onToggle={() => toggle(def.facet, o.id)}
          />
        ))}
      </div>
    </div>
  );
}

function AgentPicker({ agentDef, roleDef }: { agentDef: FacetDef; roleDef: FacetDef | undefined }) {
  const agents = useData((s) => s.agents);
  const page = useLibrary((s) => s.page);
  const facets = useLibrary((s) => s.query.facets);
  const toggle = useLibrary((s) => s.toggleFacet);
  const groups = useMemo(() => groupAgentsByRole(agents), [agents]);
  const counts = page?.facetCounts.agent ?? {};
  const roleCounts = page?.facetCounts.role ?? {};
  const selAgents = facets.agent ?? [];
  const selRoles = facets.role ?? [];
  const agentIds = new Set(agents.map((a) => a.id));
  const others = facetOptions(agentDef, page, selAgents).filter((o) => !agentIds.has(o.id));

  return (
    <div className="agent-picker" role="group" aria-label="Valorant agents">
      {groups.map((g) => (
        <div key={g.role} className="agent-group">
          <button
            type="button"
            className={`role-head${selRoles.includes(g.role) ? " selected" : ""}`}
            aria-pressed={selRoles.includes(g.role)}
            disabled={!roleDef}
            onClick={() => toggle("role", g.role)}
            title={`All ${g.label.toLowerCase()}s`}
          >
            <span aria-hidden="true">{g.emoji}</span> {g.label}
            <span className="chip-count">{roleCounts[g.role] ?? 0}</span>
          </button>
          <div className="agent-list">
            {g.agents.map((a) => {
              const selected = selAgents.includes(a.id);
              const count = counts[a.id] ?? 0;
              return (
                <button
                  key={a.id}
                  type="button"
                  className={`agent-btn${selected ? " selected" : ""}${count === 0 && !selected ? " empty" : ""}`}
                  aria-pressed={selected}
                  aria-label={`${a.name} (${count})`}
                  onClick={() => toggle("agent", a.id)}
                >
                  {a.iconUrl ? (
                    <img src={a.iconUrl} alt="" width={22} height={22} loading="lazy" />
                  ) : (
                    <span className="agent-initial" aria-hidden="true">
                      {a.name.slice(0, 1)}
                    </span>
                  )}
                  <span className="agent-name">{a.name}</span>
                  <span className="chip-count">{count}</span>
                </button>
              );
            })}
          </div>
        </div>
      ))}
      {others.length > 0 && (
        <div className="agent-group">
          <span className="role-head static">Other voices</span>
          <div className="agent-list">
            {others.map((o) => (
              <Chip key={o.id} size="sm" label={o.label} emoji={o.emoji} count={o.count} selected={o.selected} onToggle={() => toggle("agent", o.id)} />
            ))}
          </div>
        </div>
      )}
    </div>
  );
}

/** Category chips plus the category-specific facet rows (meme type, VALORANT agents, line type). */
export function CategoryBar() {
  const taxonomy = useLibrary((s) => s.taxonomy);
  const categories = useLibrary((s) => s.query.facets.category ?? NO_VALUES);
  const def = (f: Facet) => facetDef(taxonomy, f);
  const category = def("category");
  const memeType = def("memeType");
  const agent = def("agent");
  const lineType = def("lineType");
  if (!category) return null;
  return (
    <div className="category-bar">
      <ChipRow def={category} label="Category" size="lg" />
      {categories.includes("memes") && memeType && <ChipRow def={memeType} label="Meme type" />}
      {categories.includes("valorant") && agent && (
        <div className="valorant-filters">
          <AgentPicker agentDef={agent} roleDef={def("role")} />
          {lineType && <ChipRow def={lineType} label="Line type" size="sm" />}
        </div>
      )}
    </div>
  );
}
