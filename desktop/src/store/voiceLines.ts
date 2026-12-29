/**
 * Valorant voice-line adds that outlive the agent panel: lines being added, failed lines and the
 * running bulk job. `app://voice-line-import` events (wired in `events.ts`) keep it current, so a
 * panel that is left and re-opened during a bulk add shows its progress and Cancel again.
 */
import { create } from "zustand";
import type { VoiceLineImportSummary, VoiceLineResult } from "../bindings";
import { api } from "../lib/api";
import { plural } from "../lib/format";
import { errorText } from "./run";
import { toast } from "./toasts";

/** A running multi-line add (one at a time: the core's Cancel stops every import). */
export interface VoiceLineJob {
  agentId: string;
  agentName: string;
  /** What is being added, e.g. "all Jett lines", "Kills", "3 matching lines". */
  label: string;
  ids: ReadonlySet<string>;
  finished: ReadonlySet<string>;
  cancelling: boolean;
}

interface VoiceLineImportStore {
  /** Lines being added, by agent id. */
  pending: Record<string, ReadonlySet<string>>;
  /** Why a line couldn't be added, by agent id → line id. */
  failed: Record<string, Record<string, string>>;
  job: VoiceLineJob | null;
  /** Mark lines as being added (and start a bulk job when `job` is given). */
  begin(agentId: string, ids: readonly string[], job?: { agentName: string; label: string }): void;
  /** One line finished (from the progress event or the command's summary). */
  apply(agentId: string, r: VoiceLineResult): void;
  /** The import call for `ids` returned (or failed): they are no longer pending; its job ends. */
  end(agentId: string, ids: readonly string[]): void;
  /** Forget the failures of an agent (after a reload). */
  clearFailed(agentId: string): void;
  setCancelling(): void;
}

/** Initial voice-line import state. */
export const initialVoiceLineImports = {
  pending: {} as Record<string, ReadonlySet<string>>,
  failed: {} as Record<string, Record<string, string>>,
  job: null as VoiceLineJob | null,
};

const EMPTY: ReadonlySet<string> = new Set();

/** Voice-line adds in progress (see the module comment). */
export const useVoiceLineImports = create<VoiceLineImportStore>()((set) => ({
  ...initialVoiceLineImports,
  begin(agentId, ids, job) {
    set((s) => ({
      pending: { ...s.pending, [agentId]: new Set([...(s.pending[agentId] ?? EMPTY), ...ids]) },
      job: job ? { agentId, agentName: job.agentName, label: job.label, ids: new Set(ids), finished: new Set(), cancelling: false } : s.job,
    }));
  },
  apply(agentId, r) {
    set((s) => {
      const out: Partial<VoiceLineImportStore> = {};
      const pend = s.pending[agentId];
      if (pend?.has(r.lineId)) {
        const next = new Set(pend);
        next.delete(r.lineId);
        out.pending = { ...s.pending, [agentId]: next };
      }
      const fails = s.failed[agentId] ?? {};
      if (r.status === "failed") out.failed = { ...s.failed, [agentId]: { ...fails, [r.lineId]: r.error ?? "Couldn't add this line." } };
      else if (r.lineId in fails) {
        const next = { ...fails };
        delete next[r.lineId];
        out.failed = { ...s.failed, [agentId]: next };
      }
      const j = s.job;
      if (j && j.agentId === agentId && j.ids.has(r.lineId) && !j.finished.has(r.lineId)) out.job = { ...j, finished: new Set(j.finished).add(r.lineId) };
      return out;
    });
  },
  end(agentId, ids) {
    set((s) => {
      const pend = s.pending[agentId] ?? EMPTY;
      const done = new Set(ids);
      const job = s.job && s.job.agentId === agentId && [...s.job.ids].every((id) => done.has(id)) ? null : s.job;
      return { pending: { ...s.pending, [agentId]: new Set([...pend].filter((id) => !done.has(id))) }, job };
    });
  },
  clearFailed(agentId) {
    set((s) => (s.failed[agentId] ? { failed: { ...s.failed, [agentId]: {} } } : s));
  },
  setCancelling() {
    set((s) => (s.job ? { job: { ...s.job, cancelling: true } } : s));
  },
}));

/** Toast text of a finished bulk add. */
export function summaryMessage(agentName: string, s: VoiceLineImportSummary): string {
  const parts = [`Added ${plural(s.imported, `${agentName} voice line`)}`];
  if (s.skipped) parts.push(`${s.skipped} already in your library`);
  if (s.failed) parts.push(`${s.failed} failed`);
  let text = parts.length > 1 ? `${parts[0]} (${parts.slice(1).join(", ")})` : parts[0]!;
  const reason = s.results.find((r) => r.status === "failed")?.error;
  if (reason) text += `. ${s.failed > 1 ? "First problem" : "Problem"}: ${reason}`;
  return s.cancelled ? `Stopped. ${text}` : text;
}

/** What to add: the lines' ids, and how to talk about them. */
export interface VoiceLineAdd {
  agentId: string;
  agentName: string;
  ids: readonly string[];
  /** e.g. "all Jett lines", "Kills" or, for one line, its name. */
  label: string;
  /** A bulk add (progress, Cancel and a summary toast) rather than one line. */
  bulk: boolean;
}

/**
 * Add voice lines through the core and report the outcome in toasts. Lives outside the panel so
 * the job finishes (and is reported) even when the panel is closed meanwhile.
 */
export async function addVoiceLines(add: VoiceLineAdd): Promise<VoiceLineImportSummary | null> {
  const store = useVoiceLineImports.getState();
  const { agentId, ids, label } = add;
  store.begin(agentId, ids, add.bulk ? { agentName: add.agentName, label } : undefined);
  let summary: VoiceLineImportSummary;
  try {
    summary = await api.importVoiceLines(agentId, [...ids]);
  } catch (e) {
    useVoiceLineImports.getState().end(agentId, ids);
    toast("error", `Couldn't add ${add.bulk ? label : `“${label}”`}: ${errorText(e)}`);
    return null;
  }
  const s = useVoiceLineImports.getState();
  for (const r of summary.results) s.apply(agentId, r);
  s.end(agentId, ids);
  if (add.bulk) {
    toast(summary.failed ? "warning" : summary.cancelled ? "info" : "success", summaryMessage(add.agentName, summary));
  } else if (summary.failed) {
    const r = summary.results.find((x) => x.status === "failed");
    toast("error", `Couldn't add “${label}”: ${r?.error ?? "unknown error"}`);
  } else if (summary.imported) {
    toast("success", `Added “${label}” to your library`);
  } else if (summary.skipped) {
    toast("info", `“${label}” is already in your library`);
  } else if (summary.cancelled) {
    // Cancel stops every voice-line add, so a bulk add's Cancel (perhaps another agent's) ends this one too.
    toast("info", `Stopped adding “${label}”`);
  }
  return summary;
}

/** Stop every running voice-line add. */
export function cancelVoiceLineAdds(): void {
  useVoiceLineImports.getState().setCancelling();
  void api.cancelVoiceLineImport().catch((e: unknown) => toast("error", `Couldn't cancel: ${errorText(e)}`));
}
