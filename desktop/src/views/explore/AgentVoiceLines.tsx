/**
 * One agent's Valorant Wiki voice lines inside Explore → Agents: lines grouped by wiki section,
 * previews played from the core's bytes (blob URL), and one-click, per-section or bulk adds with
 * progress and Cancel. Imports are tagged by the core (agent, role, line type, language) and keep
 * the personal-use provenance and attribution. Adds in progress live in `store/voiceLines`, so they
 * survive leaving the panel.
 */
import { memo, useCallback, useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from "react";
import type { AgentVoiceLines as VoiceLinePage, ValorantAgent, VoiceLine, VoiceLineResult } from "../../bindings";
import { Badge } from "../../components/controls";
import { Icon } from "../../components/Icon";
import { api, on } from "../../lib/api";
import { plural, titleCase } from "../../lib/format";
import { openExternal } from "../../lib/platform";
import { useApp } from "../../store/app";
import { useData } from "../../store/data";
import { confirmDialog } from "../../store/dialogs";
import { useLibrary } from "../../store/library";
import { errorText } from "../../store/run";
import { toast } from "../../store/toasts";
import { useUi } from "../../store/ui";
import { addVoiceLines, cancelVoiceLineAdds, useVoiceLineImports, type VoiceLineJob } from "../../store/voiceLines";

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

/**
 * Text of the screen-reader status for a bulk add. It only changes at the start, every tenth of
 * the job and on Cancel, so a long add isn't re-read after every line.
 */
export function jobAnnouncement(job: VoiceLineJob | null): string {
  if (!job) return "";
  if (job.cancelling) return "Cancelling…";
  const total = job.ids.size;
  const tenth = total ? Math.floor((job.finished.size * 10) / total) : 0;
  return tenth === 0 ? `Adding ${job.label}: ${plural(total, "line")}` : `Adding ${job.label}: ${tenth * 10}% done`;
}

/** Toolbar "Add all" text: what is left to add among the visible lines. */
export function addAllLabel(visible: number, remaining: number, adding: boolean): string {
  if (remaining > 0 || visible === 0) return `Add all ${remaining}`;
  return adding ? "Adding…" : "All added";
}

function audioMime(lineId: string): string {
  const ext = lineId.split(".").pop()?.toLowerCase();
  if (ext === "mp3") return "audio/mpeg";
  if (ext === "wav") return "audio/wav";
  if (ext === "ogg" || ext === "oga") return "audio/ogg";
  return "";
}

/** Focus was dropped (its element went away): nothing in the document has it. */
export function focusLost(): boolean {
  return !document.activeElement || document.activeElement === document.body;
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

const NO_LINES: ReadonlySet<string> = new Set();
const NO_FAILURES: Record<string, string> = {};

/** Lines being added outside `job` (single adds, possibly of other agents). */
export function otherPendingCount(pending: Record<string, ReadonlySet<string>>, job: VoiceLineJob | null): number {
  let n = 0;
  for (const [agentId, ids] of Object.entries(pending)) {
    for (const id of ids) if (!(job && job.agentId === agentId && job.ids.has(id))) n += 1;
  }
  return n;
}

/**
 * The running bulk add (of any agent: Cancel stops every import), with Cancel, plus a polite,
 * throttled status for screen readers. The status element stays mounted so it is announced.
 */
export function VoiceLineJobProgress() {
  const job = useVoiceLineImports((s) => s.job);
  const others = useVoiceLineImports((s) => otherPendingCount(s.pending, s.job));
  const done = job?.finished.size ?? 0;
  const noteId = useId();
  return (
    <>
      {job && (
        <div className="vl-progress card">
          <progress aria-label="Adding voice lines" value={done} max={job.ids.size} />
          <span>
            {job.cancelling ? "Cancelling…" : `Adding ${job.label}:`} {done} of {job.ids.size}
          </span>
          {others > 0 && !job.cancelling && (
            <span className="hint" id={noteId}>
              Cancel also stops {plural(others, "other line")} being added.
            </span>
          )}
          <button
            type="button"
            className="btn btn-sm"
            aria-disabled={job.cancelling || undefined}
            aria-describedby={others > 0 && !job.cancelling ? noteId : undefined}
            onClick={() => {
              if (!job.cancelling) cancelVoiceLineAdds();
            }}
          >
            Cancel
          </button>
        </div>
      )}
      <p className="sr-only" role="status">
        {jobAnnouncement(job)}
      </p>
    </>
  );
}

interface LineType {
  label: string;
  emoji: string | null;
}

interface RowProps {
  line: VoiceLine;
  type: LineType | null;
  /** Name of the agent speaking when it isn't the panel's agent (an interaction reply). */
  speaker: string | null;
  isAdded: boolean;
  isPending: boolean;
  isPlaying: boolean;
  isLoading: boolean;
  /** Why the last add failed. */
  error: string | undefined;
  /** Another add (a bulk job) is running. */
  blocked: boolean;
  onPreview(line: VoiceLine): void;
  onAdd(line: VoiceLine): void;
}

/** One line: preview, text, type, failure reason and Add / Adding… / Retry / Added (always one focusable button). */
const VoiceLineRow = memo(function VoiceLineRow({ line, type, speaker, isAdded, isPending, isPlaying, isLoading, error, blocked, onPreview, onAdd }: RowProps) {
  const errorId = useId();
  const showError = Boolean(error) && !isAdded;
  const inactive = isAdded || isPending || blocked;
  return (
    <li className={`vl-line${isAdded ? " added" : ""}`}>
      <button
        type="button"
        className={`icon-btn${isPlaying ? " on" : ""}`}
        aria-label={`Preview “${line.name}”`}
        aria-pressed={isPlaying || isLoading}
        onClick={() => onPreview(line)}
      >
        <Icon name={isPlaying || isLoading ? "stop" : "play"} size={14} />
      </button>
      <span className={`vl-text${line.transcript ? "" : " untranscribed"}`}>
        {line.transcript ? `“${line.transcript}”` : line.name}
        {line.take && <span className="hint"> · take {line.take}</span>}
        {speaker && <span className="hint"> · spoken by {speaker}</span>}
      </span>
      {type && (
        <span className="chip static chip-sm vl-type">
          {type.emoji && <span aria-hidden="true">{type.emoji} </span>}
          {type.label}
        </span>
      )}
      {showError && (
        <span className="field-error vl-error" id={errorId}>
          {error}
        </span>
      )}
      <button
        type="button"
        className={isAdded ? "vl-added" : "btn btn-sm"}
        aria-disabled={inactive || undefined}
        aria-label={isAdded ? `Added “${line.name}”` : isPending ? `Adding “${line.name}”` : showError ? `Retry “${line.name}”` : `Add “${line.name}”`}
        aria-describedby={showError ? errorId : undefined}
        onClick={() => {
          if (!inactive) onAdd(line);
        }}
      >
        {isAdded ? (
          <>
            <Icon name="check" size={14} /> Added
          </>
        ) : isPending ? (
          "Adding…"
        ) : showError ? (
          "Retry"
        ) : (
          "Add"
        )}
      </button>
    </li>
  );
});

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
  const pending = useVoiceLineImports((s) => s.pending[agent.id] ?? NO_LINES);
  const failed = useVoiceLineImports((s) => s.failed[agent.id] ?? NO_FAILURES);
  const job = useVoiceLineImports((s) => s.job);
  const [page, setPage] = useState<VoiceLinePage | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [filter, setFilter] = useState("");
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const [added, setAdded] = useState<Record<string, string>>({});
  const [playing, setPlaying] = useState<string | null>(null);
  const [loadingPreview, setLoadingPreview] = useState<string | null>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const addAllRef = useRef<HTMLButtonElement>(null);
  /** The button that started this panel's bulk add (focus goes back there when it ends). */
  const jobOrigin = useRef<HTMLElement | null>(null);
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
      loadedVersion.current = useApp.getState().state?.libraryVersion;
      try {
        const p = await api.getAgentVoiceLines(agent.id, refresh);
        setPage(p);
        setError(null);
        syncAdded(p);
        if (refresh) useVoiceLineImports.getState().clearFailed(agent.id);
      } catch (e) {
        // A failed reload keeps the list already shown; the error shows above it.
        setError(errorText(e));
      } finally {
        setLoading(false);
      }
      if (focusLost()) headingRef.current?.focus();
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

  const markAdded = useCallback((r: VoiceLineResult) => {
    if (!r.clipId || (r.status !== "imported" && r.status !== "skipped")) return;
    const clipId = r.clipId;
    setAdded((prev) => (prev[r.lineId] === clipId ? prev : { ...prev, [r.lineId]: clipId }));
  }, []);

  useEffect(() => {
    let off: (() => void) | null = null;
    let live = true;
    void on("app://voice-line-import", (p) => {
      if (p.agentId === agent.id) markAdded(p.result);
    }).then((unlisten) => {
      if (live) off = unlisten;
      else unlisten();
    });
    return () => {
      live = false;
      off?.();
    };
  }, [agent.id, markAdded]);

  // A bulk add ended (or was cancelled) and its Cancel button took the focus with it.
  const hasJob = job !== null;
  const hadJob = useRef(hasJob);
  useEffect(() => {
    if (hasJob === hadJob.current) return;
    hadJob.current = hasJob;
    if (hasJob || !focusLost()) return;
    const origin = jobOrigin.current;
    jobOrigin.current = null;
    (origin?.isConnected ? origin : (addAllRef.current ?? headingRef.current))?.focus();
  }, [hasJob]);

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

  const addLines = async (lines: readonly VoiceLine[], label: string, bulk: boolean, origin: HTMLElement | null = null) => {
    const todo = lines.filter((l) => !added[l.id] && !pending.has(l.id)).map((l) => l.id);
    if (todo.length === 0 || !(await ensureNoticeAccepted())) return;
    if (bulk) jobOrigin.current = origin;
    const summary = await addVoiceLines({ agentId: agent.id, agentName: agent.name, ids: todo, label, bulk });
    for (const r of summary?.results ?? []) markAdded(r);
  };

  // Rows are memoized: hand them stable callbacks that call the latest closures.
  const latest = useRef({ preview, addLines });
  latest.current = { preview, addLines };
  const onPreview = useCallback((line: VoiceLine) => void latest.current.preview(line), []);
  const onAdd = useCallback((line: VoiceLine) => void latest.current.addLines([line], line.name, false), []);

  // ---------------------------------------------------------------- derived

  // Keyed on the facet's values, not the taxonomy object (refetched after every library change).
  const typeKey = useMemo(
    () =>
      (taxonomy.find((d) => d.facet === "lineType")?.values ?? [])
        .map((v) => `${v.id}\t${v.label}\t${v.emoji ?? ""}`)
        .join("\n"),
    [taxonomy],
  );
  const types = useMemo(() => {
    const out = new Map<string, LineType>();
    for (const row of typeKey.split("\n")) {
      const [id, label, emoji] = row.split("\t");
      if (id && label) out.set(id, { label, emoji: emoji || null });
    }
    return out;
  }, [typeKey]);
  // Same object per id on every render, so memoized rows don't re-render for a fallback label.
  const lineType = useCallback(
    (id: string | null): LineType | null => {
      if (!id) return null;
      let t = types.get(id);
      if (!t) {
        t = { label: titleCase(id), emoji: null };
        types.set(id, t);
      }
      return t;
    },
    [types],
  );
  const agents = useData((s) => s.agents);
  const speakerName = useCallback(
    (id: string | null): string | null => (id && id !== agent.id ? (agents.find((a) => a.id === id)?.name ?? titleCase(id)) : null),
    [agents, agent.id],
  );

  const needle = filter.trim().toLowerCase();
  const lines = useMemo(() => page?.lines ?? [], [page]);
  const visible = useMemo(() => lines.filter((l) => lineMatches(l, needle, lineType(l.lineType)?.label ?? "")), [lines, needle, lineType]);
  const groups = useMemo(() => groupLines(visible), [visible]);
  const notAdded = (ls: readonly VoiceLine[]) => ls.filter((l) => !added[l.id] && !pending.has(l.id));
  const remaining = notAdded(visible);
  const addedCount = lines.filter((l) => added[l.id]).length;

  const addAll = async (origin: HTMLElement) => {
    if (busy || remaining.length === 0) return;
    const todo = remaining;
    const n = todo.length;
    if (!(await ensureNoticeAccepted())) return;
    const ok = await confirmDialog({
      title: needle ? `Add ${plural(n, "matching line")}?` : `Add all ${agent.name} voice lines?`,
      message: `This downloads about ${plural(n, "voice line")} from the Valorant Wiki, two at a time, and adds them to your library. Lines already in your library are skipped. You can cancel at any time.`,
      confirmLabel: `Add ${n}`,
    });
    if (ok) await addLines(todo, needle ? plural(n, `matching ${agent.name} line`) : `all ${agent.name} lines`, true, origin);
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
  const refreshing = loading && page !== null;
  const visibleAdding = visible.some((l) => pending.has(l.id));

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
          {refreshing && <span className="hint">Refreshing…</span>}
          <button type="button" className="btn btn-sm" onClick={onShowInLibrary}>
            Show {libraryCount} in Library
          </button>
          {page && (
            <button type="button" className="link-btn" onClick={() => void openExternal(page.pageUrl)}>
              Wiki page <Icon name="external" size={12} />
            </button>
          )}
          <button
            type="button"
            className="icon-btn"
            aria-label="Reload from the Valorant Wiki"
            title="Reload from the Valorant Wiki"
            aria-disabled={loading || busy || undefined}
            onClick={() => {
              if (!loading && !busy) void load(true);
            }}
          >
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
          {page && <p className="hint">Showing the list loaded earlier.</p>}
          {problem === "changed" && <p className="hint">Sounder can read it again once its reader is updated: check for a Sounder update, or try again later.</p>}
          <div className="row-gap">
            {problem === "disabled" ? (
              <button type="button" className="btn btn-sm" onClick={() => setExploreTab("sources")}>
                View sources
              </button>
            ) : (
              <button
                type="button"
                className="btn btn-sm"
                aria-disabled={loading || busy || undefined}
                onClick={() => {
                  if (!loading && !busy) void load(true);
                }}
              >
                {loading ? "Retrying…" : "Try again"}
              </button>
            )}
          </div>
        </div>
      )}

      {page && lines.length === 0 && !problem && (
        <div className="empty">
          <p className="empty-title">No voice lines for {agent.name} yet</p>
          <p>The Valorant Wiki doesn't list {agent.name}'s voice lines yet. New agents usually get theirs a little after release.</p>
          <button
            type="button"
            className="btn"
            aria-disabled={loading || undefined}
            onClick={() => {
              if (!loading) void load(true);
            }}
          >
            Check again
          </button>
        </div>
      )}

      {!(page && lines.length > 0) && <VoiceLineJobProgress />}

      {page && lines.length > 0 && (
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
            <button
              ref={addAllRef}
              type="button"
              className="btn btn-primary"
              aria-disabled={busy || remaining.length === 0 || undefined}
              onClick={(e) => void addAll(e.currentTarget)}
            >
              <Icon name="download" size={14} /> {addAllLabel(visible.length, remaining.length, visibleAdding)}
            </button>
          </div>
          {needle && (
            <p className="hint" aria-live="polite">
              {visible.length} of {plural(lines.length, "line")} match
            </p>
          )}

          <VoiceLineJobProgress />

          {groups.length === 0 && <p className="hint">No lines match “{filter.trim()}”.</p>}

          {groups.map((g, gi) => {
            const open = !collapsed.has(g.key);
            const left = notAdded(g.lines);
            const adding = g.lines.some((l) => pending.has(l.id));
            const bodyId = `vl-group-${gi}`;
            return (
              <div key={g.key} className="vl-group card">
                <div className="vl-group-head">
                  <h3>
                    <button
                      type="button"
                      className="vl-toggle"
                      aria-expanded={open}
                      aria-controls={bodyId}
                      aria-label={`${g.title}, ${plural(g.lines.length, "line")}`}
                      onClick={() => toggle(g.key)}
                    >
                      <Icon name={open ? "chevronDown" : "chevronRight"} size={14} />
                      <span>{g.title}</span>
                      <span className="count">{g.lines.length}</span>
                    </button>
                  </h3>
                  <button
                    type="button"
                    className="btn btn-sm"
                    aria-disabled={busy || left.length === 0 || undefined}
                    aria-label={left.length ? `Add all ${left.length} in ${g.title}` : adding ? `Adding ${g.title}` : `All of ${g.title} added`}
                    onClick={(e) => {
                      if (!busy && left.length) void addLines(left, `“${g.title}” (${agent.name})`, true, e.currentTarget);
                    }}
                  >
                    {left.length ? `Add all (${left.length})` : adding ? "Adding…" : "All added"}
                  </button>
                </div>
                {open && (
                  <ul id={bodyId} className="vl-lines" aria-label={`${g.title} lines`}>
                    {g.lines.map((line) => (
                      <VoiceLineRow
                        key={line.id}
                        line={line}
                        type={lineType(line.lineType)}
                        speaker={speakerName(line.speakerId)}
                        isAdded={Boolean(added[line.id])}
                        isPending={pending.has(line.id)}
                        isPlaying={playing === line.id}
                        isLoading={loadingPreview === line.id}
                        error={failed[line.id]}
                        blocked={job !== null}
                        onPreview={onPreview}
                        onAdd={onAdd}
                      />
                    ))}
                  </ul>
                )}
              </div>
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
