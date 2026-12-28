/**
 * One agent's Valorant Wiki voice lines inside Explore → Agents: lines grouped by wiki section,
 * previews played from the core's bytes (blob URL), and one-click, per-section or bulk adds with
 * progress and Cancel. Imports are tagged by the core (agent, role, line type, language) and keep
 * the personal-use provenance and attribution.
 */
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import type { AgentVoiceLines as VoiceLinePage, ValorantAgent, VoiceLine, VoiceLineImportSummary, VoiceLineResult } from "../../bindings";
import { Badge } from "../../components/controls";
import { Icon } from "../../components/Icon";
import { api, on } from "../../lib/api";
import { facetValue } from "../../lib/facets";
import { plural, titleCase } from "../../lib/format";
import { openExternal } from "../../lib/platform";
import { useApp } from "../../store/app";
import { confirmDialog } from "../../store/dialogs";
import { useLibrary } from "../../store/library";
import { errorText } from "../../store/run";
import { toast } from "../../store/toasts";
import { useUi } from "../../store/ui";

/** Shown once, before the first add (then remembered in `settings.ui.valorantLinesNoticeAccepted`). */
export const VOICE_LINES_NOTICE =
  "Valorant voice lines are © Riot Games. Sounder doesn't host them: each line is downloaded from the Valorant Wiki (Fandom) " +
  "straight to this PC, for your personal, non-commercial use only. Don't sell or redistribute them.";

/** How the panel presents a failed list request (keyed on the core's message starts). */
export type WikiProblem = "offline" | "changed" | "disabled" | "other";

/** Classify a core error message. */
export function wikiProblem(message: string): WikiProblem {
  if (message.startsWith("Couldn't reach the Valorant Wiki")) return "offline";
  if (message.startsWith("The Valorant Wiki page changed")) return "changed";
  if (message.includes("switched off")) return "disabled";
  return "other";
}

/** Lines under one wiki heading path, in page order. */
export interface LineGroup {
  key: string;
  title: string;
  lines: VoiceLine[];
}

/** Group lines by their section path (first appearance order). */
export function groupLines(lines: readonly VoiceLine[]): LineGroup[] {
  const groups = new Map<string, LineGroup>();
  for (const line of lines) {
    const title = line.section.length ? line.section.join(" › ") : "Other";
    let g = groups.get(title);
    if (!g) {
      g = { key: title, title, lines: [] };
      groups.set(title, g);
    }
    g.lines.push(line);
  }
  return [...groups.values()];
}

/** Whether `line` matches the (lower-cased) filter text: transcript/name, section or line type. */
export function lineMatches(line: VoiceLine, needle: string, lineTypeLabel: string): boolean {
  if (!needle) return true;
  const hay = [line.name, line.transcript ?? "", line.section.join(" "), lineTypeLabel, line.lineType ?? ""].join("\n").toLowerCase();
  return needle
    .split(/\s+/)
    .filter(Boolean)
    .every((word) => hay.includes(word));
}

function audioMime(lineId: string): string {
  const ext = lineId.split(".").pop()?.toLowerCase();
  if (ext === "mp3") return "audio/mpeg";
  if (ext === "wav") return "audio/wav";
  if (ext === "ogg" || ext === "oga") return "audio/ogg";
  return "";
}

/** A running multi-line add. */
interface Job {
  label: string;
  ids: Set<string>;
  finished: Set<string>;
  cancelling: boolean;
}

/** Ask for the one-time personal-use notice; `true` when it is (or was already) accepted. */
async function ensureNoticeAccepted(): Promise<boolean> {
  if (useApp.getState().state?.settings.ui.valorantLinesNoticeAccepted) return true;
  const ok = await confirmDialog({ title: "Valorant voice lines are for personal use", message: VOICE_LINES_NOTICE, confirmLabel: "I understand" });
  if (!ok) return false;
  await useApp.getState().updateSettings((d) => {
    d.ui.valorantLinesNoticeAccepted = true;
  });
  return true;
}

function summaryMessage(agentName: string, s: VoiceLineImportSummary): string {
  const parts = [`Added ${plural(s.imported, `${agentName} voice line`)}`];
  if (s.skipped) parts.push(`${s.skipped} already in your library`);
  if (s.failed) parts.push(`${s.failed} failed`);
  const text = parts.length > 1 ? `${parts[0]} (${parts.slice(1).join(", ")})` : parts[0]!;
  return s.cancelled ? `Stopped. ${text}` : text;
}

interface Props {
  agent: ValorantAgent;
  /** The agent's clips in the library. */
  libraryCount: number;
  onBack(): void;
  /** "Show N in Library": the Library filtered to the agent's clips. */
  onShowInLibrary(): void;
}

/** The voice-line panel of one agent. */
export function AgentVoiceLines({ agent, libraryCount, onBack, onShowInLibrary }: Props) {
  const taxonomy = useLibrary((s) => s.taxonomy);
  const version = useApp((s) => s.state?.libraryVersion);
  const setExploreTab = useUi((s) => s.setExploreTab);
  const [page, setPage] = useState<VoiceLinePage | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [filter, setFilter] = useState("");
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const [added, setAdded] = useState<Record<string, string>>({});
  const [pending, setPending] = useState<Set<string>>(new Set());
  const [failed, setFailed] = useState<Record<string, string>>({});
  const [job, setJob] = useState<Job | null>(null);
  const [playing, setPlaying] = useState<string | null>(null);
  const [loadingPreview, setLoadingPreview] = useState<string | null>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const loadedVersion = useRef<number | undefined>(undefined);
  const audio = useRef<{ el: HTMLAudioElement; url: string } | null>(null);
  const previewSeq = useRef(0);
  const busy = job !== null || pending.size > 0;

  const syncAdded = useCallback((p: VoiceLinePage) => {
    const next: Record<string, string> = {};
    for (const l of p.lines) if (l.clipId) next[l.id] = l.clipId;
    setAdded(next);
  }, []);

  const load = useCallback(
    async (refresh: boolean) => {
      setLoading(true);
      setError(null);
      loadedVersion.current = useApp.getState().state?.libraryVersion;
      try {
        const p = await api.getAgentVoiceLines(agent.id, refresh);
        setPage(p);
        syncAdded(p);
        setFailed({});
      } catch (e) {
        setError(errorText(e));
      } finally {
        setLoading(false);
      }
    },
    [agent.id, syncAdded],
  );

  useEffect(() => {
    headingRef.current?.focus();
    void load(false);
  }, [load]);

  // Library changes elsewhere (deleted clips, other imports): refresh the Added state when idle.
  useEffect(() => {
    if (!page || busy || version === undefined || version === loadedVersion.current) return;
    loadedVersion.current = version;
    let live = true;
    void api.getAgentVoiceLines(agent.id, false).then(
      (p) => {
        if (live) syncAdded(p);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [agent.id, busy, page, syncAdded, version]);

  const applyResult = useCallback((r: VoiceLineResult) => {
    setPending((prev) => {
      if (!prev.has(r.lineId)) return prev;
      const next = new Set(prev);
      next.delete(r.lineId);
      return next;
    });
    if (r.clipId && (r.status === "imported" || r.status === "skipped")) {
      const clipId = r.clipId;
      setAdded((prev) => ({ ...prev, [r.lineId]: clipId }));
    }
    setFailed((prev) => {
      if (r.status === "failed") return { ...prev, [r.lineId]: r.error ?? "Couldn't add this line" };
      if (!(r.lineId in prev)) return prev;
      const next = { ...prev };
      delete next[r.lineId];
      return next;
    });
    setJob((j) => {
      if (!j || !j.ids.has(r.lineId) || j.finished.has(r.lineId)) return j;
      return { ...j, finished: new Set(j.finished).add(r.lineId) };
    });
  }, []);

  useEffect(() => {
    let off: (() => void) | null = null;
    let live = true;
    void on("app://voice-line-import", (p) => {
      if (p.agentId === agent.id) applyResult(p.result);
    }).then((unlisten) => {
      if (live) off = unlisten;
      else unlisten();
    });
    return () => {
      live = false;
      off?.();
    };
  }, [agent.id, applyResult]);

  // ---------------------------------------------------------------- preview

  const stopPreview = useCallback(() => {
    previewSeq.current += 1;
    const a = audio.current;
    audio.current = null;
    if (a) {
      a.el.pause();
      URL.revokeObjectURL(a.url);
    }
    setPlaying(null);
    setLoadingPreview(null);
  }, []);

  useEffect(() => stopPreview, [stopPreview]);

  const preview = async (line: VoiceLine) => {
    if (playing === line.id || loadingPreview === line.id) {
      stopPreview();
      return;
    }
    stopPreview();
    const seq = previewSeq.current;
    setLoadingPreview(line.id);
    try {
      const bytes = await api.previewVoiceLine(agent.id, line.id);
      if (seq !== previewSeq.current) return;
      const url = URL.createObjectURL(new Blob([bytes], { type: audioMime(line.id) }));
      const el = new Audio(url);
      audio.current = { el, url };
      el.addEventListener("ended", () => {
        if (audio.current?.el === el) stopPreview();
      });
      setLoadingPreview(null);
      setPlaying(line.id);
      await el.play();
    } catch (e) {
      if (seq !== previewSeq.current) return;
      stopPreview();
      toast("error", `Couldn't preview “${line.name}”: ${errorText(e)}`);
    }
  };

  // ---------------------------------------------------------------- adding

  const addLines = async (lines: readonly VoiceLine[], label: string, bulk: boolean) => {
    const todo = lines.filter((l) => !added[l.id] && !pending.has(l.id)).map((l) => l.id);
    if (todo.length === 0 || !(await ensureNoticeAccepted())) return;
    setPending((prev) => new Set([...prev, ...todo]));
    if (bulk) setJob({ label, ids: new Set(todo), finished: new Set(), cancelling: false });
    let summary: VoiceLineImportSummary;
    try {
      summary = await api.importVoiceLines(agent.id, todo);
    } catch (e) {
      setPending((prev) => new Set([...prev].filter((id) => !todo.includes(id))));
      setJob(null);
      toast("error", `Couldn't add ${label}: ${errorText(e)}`);
      return;
    }
    for (const r of summary.results) applyResult(r);
    setPending((prev) => new Set([...prev].filter((id) => !todo.includes(id))));
    setJob(null);
    if (bulk) {
      toast(summary.failed ? "warning" : summary.cancelled ? "info" : "success", summaryMessage(agent.name, summary));
    } else if (summary.failed) {
      const r = summary.results.find((x) => x.status === "failed");
      toast("error", `Couldn't add “${lines[0]?.name ?? label}”: ${r?.error ?? "unknown error"}`);
    }
  };

  const cancel = () => {
    setJob((j) => (j ? { ...j, cancelling: true } : j));
    void api.cancelVoiceLineImport().catch((e: unknown) => toast("error", `Couldn't cancel: ${errorText(e)}`));
  };

  // ---------------------------------------------------------------- derived

  const typeLabel = useCallback(
    (id: string | null) => {
      if (!id) return "";
      return facetValue(taxonomy, "lineType", id)?.label ?? titleCase(id);
    },
    [taxonomy],
  );
  const typeEmoji = (id: string | null) => (id ? facetValue(taxonomy, "lineType", id)?.emoji ?? null : null);
  const needle = filter.trim().toLowerCase();
  const lines = page?.lines ?? [];
  const visible = useMemo(() => lines.filter((l) => lineMatches(l, needle, typeLabel(l.lineType))), [lines, needle, typeLabel]);
  const groups = useMemo(() => groupLines(visible), [visible]);
  const notAdded = (ls: readonly VoiceLine[]) => ls.filter((l) => !added[l.id] && !pending.has(l.id));
  const remaining = notAdded(visible);
  const addedCount = lines.filter((l) => added[l.id]).length;

  const addAll = async () => {
    const n = remaining.length;
    if (!(await ensureNoticeAccepted())) return;
    const ok = await confirmDialog({
      title: needle ? `Add ${plural(n, "matching line")}?` : `Add all ${agent.name} voice lines?`,
      message: `This downloads about ${plural(n, "voice line")} from the Valorant Wiki, two at a time, and adds them to your library. Lines already in your library are skipped. You can cancel at any time.`,
      confirmLabel: `Add ${n}`,
    });
    if (ok) await addLines(remaining, needle ? `${plural(n, "matching line")}` : `all ${agent.name} lines`, true);
  };

  const toggle = (key: string) =>
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || e.defaultPrevented) return;
    const t = e.target as HTMLElement;
    if (t.tagName === "INPUT" && (t as HTMLInputElement).value) return;
    e.preventDefault();
    onBack();
  };

  // ---------------------------------------------------------------- render

  const problem = error ? wikiProblem(error) : null;
  const doneCount = job ? job.finished.size : 0;

  return (
    <section className="voice-lines" aria-labelledby="voice-lines-title" onKeyDown={onKeyDown}>
      <header className="vl-head">
        <button type="button" className="btn btn-sm" onClick={onBack} aria-label="Back to agents">
          <Icon name="chevronLeft" size={14} /> Agents
        </button>
        <h2 id="voice-lines-title" ref={headingRef} tabIndex={-1}>
          {agent.name} voice lines
        </h2>
        {page && lines.length > 0 && (
          <span className="hint">
            {plural(lines.length, "line")} · {addedCount} added
          </span>
        )}
        <div className="vl-head-actions">
          <button type="button" className="btn btn-sm" onClick={onShowInLibrary}>
            Show {libraryCount} in Library
          </button>
          {page && (
            <button type="button" className="link-btn" onClick={() => void openExternal(page.pageUrl)}>
              Wiki page <Icon name="external" size={12} />
            </button>
          )}
          <button type="button" className="icon-btn" aria-label="Reload from the Valorant Wiki" title="Reload from the Valorant Wiki" disabled={loading || busy} onClick={() => void load(true)}>
            <Icon name="refresh" size={16} />
          </button>
        </div>
      </header>

      {loading && !page && (
        <p className="hint" role="status">
          Loading {agent.name}'s voice lines from the Valorant Wiki…
        </p>
      )}

      {problem && (
        <div className={`callout ${problem === "disabled" ? "" : problem === "offline" ? "warn" : "bad"}`} role="alert">
          <p>
            <strong>
              {problem === "offline"
                ? "Can't reach the Valorant Wiki"
                : problem === "changed"
                  ? "The Valorant Wiki page changed"
                  : problem === "disabled"
                    ? "Voice lines are switched off"
                    : "Couldn't load voice lines"}
            </strong>
          </p>
          <p>{error}</p>
          {problem === "changed" && <p className="hint">Sounder can read it again once its reader is updated: check for a Sounder update, or try again later.</p>}
          <div className="row-gap">
            {problem === "disabled" ? (
              <button type="button" className="btn btn-sm" onClick={() => setExploreTab("sources")}>
                View sources
              </button>
            ) : (
              <button type="button" className="btn btn-sm" disabled={loading} onClick={() => void load(true)}>
                {loading ? "Retrying…" : "Try again"}
              </button>
            )}
          </div>
        </div>
      )}

      {page && !error && lines.length === 0 && (
        <div className="empty">
          <p className="empty-title">No voice lines for {agent.name} yet</p>
          <p>The Valorant Wiki doesn't list {agent.name}'s voice lines yet. New agents usually get theirs a little after release.</p>
          <button type="button" className="btn" disabled={loading} onClick={() => void load(true)}>
            Check again
          </button>
        </div>
      )}

      {page && !error && lines.length > 0 && (
        <>
          <div className="vl-toolbar">
            <input
              type="search"
              className="vl-filter"
              aria-label="Filter voice lines"
              placeholder="Filter lines (text, section or type)"
              value={filter}
              onChange={(e) => setFilter(e.currentTarget.value)}
            />
            <button type="button" className="btn btn-primary" disabled={busy || remaining.length === 0} onClick={() => void addAll()}>
              <Icon name="download" size={14} /> {remaining.length || pending.size ? `Add all ${remaining.length}` : "All added"}
            </button>
          </div>
          {needle && (
            <p className="hint" aria-live="polite">
              {visible.length} of {plural(lines.length, "line")} match
            </p>
          )}

          {job && (
            <div className="vl-progress card" role="status" aria-live="polite">
              <progress aria-label="Adding voice lines" value={doneCount} max={job.ids.size} />
              <span>
                {job.cancelling ? "Cancelling…" : `Adding ${job.label}:`} {doneCount} of {job.ids.size}
              </span>
              <button type="button" className="btn btn-sm" disabled={job.cancelling} onClick={cancel}>
                Cancel
              </button>
            </div>
          )}

          {groups.length === 0 && <p className="hint">No lines match “{filter.trim()}”.</p>}

          {groups.map((g, gi) => {
            const open = !collapsed.has(g.key);
            const left = notAdded(g.lines);
            const adding = g.lines.some((l) => pending.has(l.id));
            const bodyId = `vl-group-${gi}`;
            return (
              <section key={g.key} className="vl-group card" aria-label={g.title}>
                <div className="vl-group-head">
                  <h3>
                    <button type="button" className="vl-toggle" aria-expanded={open} aria-controls={bodyId} onClick={() => toggle(g.key)}>
                      <Icon name={open ? "chevronDown" : "chevronRight"} size={14} />
                      <span>{g.title}</span>
                      <span className="count">{g.lines.length}</span>
                    </button>
                  </h3>
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={busy || left.length === 0}
                    aria-label={left.length ? `Add all ${left.length} in ${g.title}` : adding ? `Adding ${g.title}` : `All of ${g.title} added`}
                    onClick={() => void addLines(left, g.title, true)}
                  >
                    {left.length ? `Add all (${left.length})` : adding ? "Adding…" : "All added"}
                  </button>
                </div>
                {open && (
                  <ul id={bodyId} className="vl-lines" aria-label={`${g.title} lines`}>
                    {g.lines.map((line) => {
                      const isAdded = Boolean(added[line.id]);
                      const isPending = pending.has(line.id);
                      const isPlaying = playing === line.id;
                      const isLoading = loadingPreview === line.id;
                      const emoji = typeEmoji(line.lineType);
                      return (
                        <li key={line.id} className={`vl-line${isAdded ? " added" : ""}`}>
                          <button
                            type="button"
                            className={`icon-btn${isPlaying ? " on" : ""}`}
                            aria-label={isPlaying || isLoading ? `Stop “${line.name}”` : `Preview “${line.name}”`}
                            aria-pressed={isPlaying}
                            onClick={() => void preview(line)}
                          >
                            <Icon name={isPlaying || isLoading ? "stop" : "play"} size={14} />
                          </button>
                          <span className={`vl-text${line.transcript ? "" : " untranscribed"}`}>
                            {line.transcript ? `“${line.transcript}”` : line.name}
                            {line.take && <span className="hint"> · take {line.take}</span>}
                          </span>
                          {line.lineType && (
                            <span className="chip static chip-sm vl-type">
                              {emoji && <span aria-hidden="true">{emoji} </span>}
                              {typeLabel(line.lineType)}
                            </span>
                          )}
                          {failed[line.id] && (
                            <span className="field-error vl-error" title={failed[line.id]}>
                              Failed
                            </span>
                          )}
                          {isAdded ? (
                            <span className="vl-added" aria-label={`Added: ${line.name}`}>
                              <Icon name="check" size={14} /> Added
                            </span>
                          ) : (
                            <button
                              type="button"
                              className="btn btn-sm"
                              disabled={isPending || job !== null}
                              aria-label={isPending ? `Adding “${line.name}”` : `Add “${line.name}”`}
                              onClick={() => void addLines([line], `“${line.name}”`, false)}
                            >
                              {isPending ? "Adding…" : failed[line.id] ? "Retry" : "Add"}
                            </button>
                          )}
                        </li>
                      );
                    })}
                  </ul>
                )}
              </section>
            );
          })}
          <p className="hint">
            <Badge tone="warn">Personal use</Badge> {page.rightsNotice}
          </p>
        </>
      )}
    </section>
  );
}
