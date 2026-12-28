/**
 * Valorant agent and role metadata used to group the agent picker by role. Mirrors
 * `VALORANT_AGENTS` in `sounder-model` (the bundled offline list).
 */
import type { ValorantAgent } from "../bindings";

/** Role ids in display order. */
export const VALORANT_ROLES = ["duelist", "initiator", "controller", "sentinel"] as const;
/** A VALORANT agent role. */
export type ValorantRole = (typeof VALORANT_ROLES)[number];

/** Role display metadata. */
export const ROLE_META: Record<ValorantRole, { label: string; emoji: string }> = {
  duelist: { label: "Duelist", emoji: "⚔️" },
  initiator: { label: "Initiator", emoji: "🔎" },
  controller: { label: "Controller", emoji: "🌫️" },
  sentinel: { label: "Sentinel", emoji: "🛡️" },
};

/** (id, name, role) of every agent known at build time. */
export const VALORANT_AGENTS: readonly (readonly [string, string, ValorantRole])[] = [
  ["astra", "Astra", "controller"],
  ["breach", "Breach", "initiator"],
  ["brimstone", "Brimstone", "controller"],
  ["chamber", "Chamber", "sentinel"],
  ["clove", "Clove", "controller"],
  ["cypher", "Cypher", "sentinel"],
  ["deadlock", "Deadlock", "sentinel"],
  ["fade", "Fade", "initiator"],
  ["gekko", "Gekko", "initiator"],
  ["harbor", "Harbor", "controller"],
  ["hush", "Hush", "duelist"],
  ["iso", "Iso", "duelist"],
  ["jett", "Jett", "duelist"],
  ["kay-o", "KAY/O", "initiator"],
  ["killjoy", "Killjoy", "sentinel"],
  ["miks", "Miks", "controller"],
  ["neon", "Neon", "duelist"],
  ["omen", "Omen", "controller"],
  ["phoenix", "Phoenix", "duelist"],
  ["raze", "Raze", "duelist"],
  ["reyna", "Reyna", "duelist"],
  ["sage", "Sage", "sentinel"],
  ["skye", "Skye", "initiator"],
  ["sova", "Sova", "initiator"],
  ["tejo", "Tejo", "initiator"],
  ["veto", "Veto", "sentinel"],
  ["viper", "Viper", "controller"],
  ["vyse", "Vyse", "sentinel"],
  ["waylay", "Waylay", "duelist"],
  ["yoru", "Yoru", "duelist"],
];

/** Non-agent "agents" of the agent facet. */
export const NON_AGENT_IDS = ["announcer", "system"] as const;

/** Role of an agent id according to the bundled list (`undefined` for unknown/non-agents). */
export function agentRole(agentId: string): ValorantRole | undefined {
  return VALORANT_AGENTS.find(([id]) => id === agentId)?.[2];
}

/** Group agents by role (roles in display order; unknown roles go to the end). */
export function groupAgentsByRole(agents: readonly ValorantAgent[]): { role: string; label: string; emoji: string; agents: ValorantAgent[] }[] {
  const groups = new Map<string, ValorantAgent[]>();
  for (const role of VALORANT_ROLES) groups.set(role, []);
  for (const a of agents) {
    const role = a.role || "other";
    if (!groups.has(role)) groups.set(role, []);
    groups.get(role)!.push(a);
  }
  return [...groups.entries()]
    .filter(([, list]) => list.length > 0)
    .map(([role, list]) => ({
      role,
      label: ROLE_META[role as ValorantRole]?.label ?? role,
      emoji: ROLE_META[role as ValorantRole]?.emoji ?? "•",
      agents: [...list].sort((x, y) => x.name.localeCompare(y.name)),
    }));
}

/** The bundled list as `ValorantAgent` objects (no icons or abilities). */
export function bundledAgents(): ValorantAgent[] {
  return VALORANT_AGENTS.map(([id, name, role]) => ({ id, name, role, uuid: null, iconUrl: null, abilities: [] }));
}
