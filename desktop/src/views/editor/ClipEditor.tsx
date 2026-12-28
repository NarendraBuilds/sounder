/**
 * Clip editor drawer (PRD FR-3.3/3.4, §12.1): name/emoji/color, tags, content flags, waveform trim,
 * fades, volume/speed/pitch, playback behavior, transcript and provenance. Edits are held in a
 * draft and saved as a minimal `ClipPatch` (`buildClipPatch`).
 */
import { useEffect, useMemo, useState } from "react";
import type { Clip, License } from "../../bindings";
import { Icon } from "../../components/Icon";
import { Drawer } from "../../components/overlay";
import { Badge, Section, SelectField, Slider, TextField, Toggle } from "../../components/controls";
import { api } from "../../lib/api";
import { CLIP_LIMITS, TILE_COLORS } from "../../lib/defaults";
import { formatDb, formatDuration, formatSigned } from "../../lib/format";
import { CONTENT_RATING_LABELS, firstGrapheme, LICENSE_LABELS, LOUDNESS_LABELS, optionsOf, OVERLAP_LABELS, PLAYBACK_MODE_LABELS } from "../../lib/labels";
import { buildClipPatch, draftFromClip, effectiveDurationMs, type ClipDraft } from "../../lib/patch";
import { openExternal } from "../../lib/platform";
import { previewClip, stopClip } from "../../store/actions";
import { useData } from "../../store/data";
import { confirmDialog } from "../../store/dialogs";
import { useLibrary } from "../../store/library";
import { run } from "../../store/run";
import { useUi } from "../../store/ui";
import { TagEditor } from "./TagEditor";
import { Waveform } from "./Waveform";

/** Replace a clip on the current library page (immediate feedback before the re-query lands). */
function replaceOnPage(clip: Clip) {
  const page = useLibrary.getState().page;
  if (!page || !page.clips.some((c) => c.id === clip.id)) return;
  useLibrary.setState({ page: { ...page, clips: page.clips.map((c) => (c.id === clip.id ? clip : c)) } });
}

function ColorPicker({ value, onChange }: { value: string; onChange(color: string): void }) {
  return (
    <div className="field">
      <span className="field-label" id="tile-color-label">
        Tile color
      </span>
      <div className="swatches" role="radiogroup" aria-labelledby="tile-color-label">
        {TILE_COLORS.map((c) => (
          <button
            key={c}
            type="button"
            role="radio"
            aria-checked={value.toLowerCase() === c}
            aria-label={c}
            className={`swatch${value.toLowerCase() === c ? " on" : ""}`}
            style={{ background: c }}
            onClick={() => onChange(c)}
          />
        ))}
        <input type="color" aria-label="Custom color" value={value} onChange={(e) => onChange(e.currentTarget.value)} />
      </div>
    </div>
  );
}

function TranscriptField({ clip, draft, setDraft, onTranscribed }: { clip: Clip; draft: ClipDraft; setDraft(d: ClipDraft): void; onTranscribed(c: Clip): void }) {
  const whisper = useData((s) => s.tools?.whisper.found ?? false);
  const openSettings = useUi((s) => s.openSettings);
  const [busy, setBusy] = useState(false);
  return (
    <div className="field">
      <label htmlFor="clip-transcript">Transcript</label>
      <textarea id="clip-transcript" rows={3} value={draft.transcript ?? ""} placeholder="What's said in the clip (searchable)" onChange={(e) => setDraft({ ...draft, transcript: e.currentTarget.value })} />
      <div className="row-gap">
        {whisper ? (
          <button
            type="button"
            className="btn btn-sm"
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              const next = await run(api.transcribeClip(clip.id), { errorPrefix: "Transcription failed" });
              setBusy(false);
              if (next) onTranscribed(next);
            }}
          >
            <Icon name="sparkles" size={14} /> {busy ? "Transcribing…" : "Transcribe (whisper)"}
          </button>
        ) : (
          <p className="hint">
            Set up whisper.cpp in{" "}
            <button type="button" className="link-btn" onClick={() => openSettings("integrations")}>
              Settings → Integrations
            </button>{" "}
            to transcribe automatically.
          </p>
        )}
      </div>
    </div>
  );
}

function ProvenanceFields({ clip, draft, setDraft }: { clip: Clip; draft: ClipDraft; setDraft(d: ClipDraft): void }) {
  const p = draft.provenance;
  if (!p) {
    return (
      <div className="field">
        <p className="hint">No source recorded (imported before provenance tracking or from a local file).</p>
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => setDraft({ ...draft, provenance: { sourceId: "local", sourceUrl: null, license: "personalUse", attribution: null, importedAt: clip.createdAt } })}
        >
          Add source & license
        </button>
      </div>
    );
  }
  const set = (patch: Partial<typeof p>) => setDraft({ ...draft, provenance: { ...p, ...patch } });
  const needsAttribution = p.license === "ccBy" || p.license === "ccByNc";
  return (
    <>
      <div className="kv">
        <span>Source</span>
        <span>
          {p.sourceId}
          {p.sourceUrl && (
            <>
              {" · "}
              <button type="button" className="link-btn" onClick={() => void openExternal(p.sourceUrl!)}>
                Open source page <Icon name="external" size={12} />
              </button>
            </>
          )}
        </span>
        <span>Imported</span>
        <span>{new Date(p.importedAt).toLocaleString()}</span>
      </div>
      <TextField label="Source URL" type="url" value={p.sourceUrl ?? ""} onChange={(v) => set({ sourceUrl: v.trim() ? v.trim() : null })} placeholder="https://…" />
      <SelectField<License> label="License" value={p.license} options={optionsOf(LICENSE_LABELS)} onChange={(license) => set({ license })} />
      <TextField
        label="Attribution"
        value={p.attribution ?? ""}
        onChange={(v) => set({ attribution: v ? v : null })}
        placeholder={needsAttribution ? "Required: “Title” by Author (license)" : "Optional"}
        hint={needsAttribution && !p.attribution?.trim() ? "CC BY clips need an attribution — it's shown in Explore → Credits." : undefined}
      />
    </>
  );
}

function ClipInfo({ clip }: { clip: Clip }) {
  return (
    <div className="kv small">
      <span>File</span>
      <span title={clip.fileName}>{clip.fileName}</span>
      <span>Source length</span>
      <span>{formatDuration(clip.sourceDurationMs)}</span>
      <span>Format</span>
      <span>
        {(clip.sourceSampleRate / 1000).toFixed(1)} kHz · {clip.sourceChannels === 1 ? "mono" : `${clip.sourceChannels} ch`}
      </span>
      <span>Loudness</span>
      <span>
        {clip.lufs === null ? "Not measured (silent or too short)" : `${clip.lufs.toFixed(1)} LUFS`}
        {clip.peakDbtp !== null && ` · peak ${clip.peakDbtp.toFixed(1)} dBTP`} · gain {formatDb(clip.normGainDb)}
      </span>
      <span>Plays</span>
      <span>{clip.playCount}</span>
    </div>
  );
}

/** Editor body for a loaded clip. */
function Editor({ original, onSaved }: { original: Clip; onSaved(c: Clip): void }) {
  const taxonomy = useLibrary((s) => s.taxonomy);
  const close = useLibrary((s) => s.openEditor);
  const [draft, setDraft] = useState<ClipDraft>(() => draftFromClip(original));
  const [saving, setSaving] = useState(false);
  const patch = useMemo(() => buildClipPatch(original, draft), [original, draft]);
  const dirty = patch !== null;
  const st = draft.settings;
  const setSettings = (s: Partial<ClipDraft["settings"]>) => setDraft((d) => ({ ...d, settings: { ...d.settings, ...s } }));

  const save = async (): Promise<boolean> => {
    if (!patch) return true;
    setSaving(true);
    const next = await run(api.updateClip(original.id, patch), { errorPrefix: "Couldn't save clip" });
    setSaving(false);
    if (!next) return false;
    replaceOnPage(next);
    onSaved(next);
    setDraft(draftFromClip(next));
    return true;
  };

  const requestClose = async () => {
    if (dirty && !(await confirmDialog({ title: "Discard unsaved changes?", message: `Your edits to “${original.name}” haven't been saved.`, confirmLabel: "Discard", danger: true }))) return;
    close(null);
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        void save();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const effective = effectiveDurationMs(original.sourceDurationMs, st);

  return (
    <Drawer
      title={
        <>
          <span aria-hidden="true">{st.emoji}</span> Edit clip
        </>
      }
      onClose={() => void requestClose()}
      footer={
        <>
          <button
            type="button"
            className="btn"
            disabled={saving}
            onClick={async () => {
              if (await save()) void previewClip(original.id);
            }}
            title="Plays in your headphones only"
          >
            <Icon name="headphones" size={16} /> {dirty ? "Save & preview" : "Preview"}
          </button>
          <button type="button" className="btn" onClick={() => void stopClip(original.id)} aria-label="Stop preview">
            <Icon name="stop" size={16} />
          </button>
          <span className="spacer" />
          {dirty && <span className="dirty-dot">Unsaved changes</span>}
          <button type="button" className="btn" disabled={!dirty || saving} onClick={() => setDraft(draftFromClip(original))}>
            Revert
          </button>
          <button type="button" className="btn btn-primary" disabled={!dirty || saving} onClick={() => void save()}>
            {saving ? "Saving…" : "Save"}
          </button>
        </>
      }
    >
      <div className="editor-top">
        <div className="field emoji-field">
          <label htmlFor="clip-emoji">Emoji</label>
          <input
            id="clip-emoji"
            className="emoji-input"
            value={st.emoji}
            onChange={(e) => {
              const g = firstGrapheme(e.currentTarget.value.replace(st.emoji, "")) || firstGrapheme(e.currentTarget.value);
              if (g) setSettings({ emoji: g });
            }}
          />
        </div>
        <TextField label="Name" value={draft.name} maxLength={120} onChange={(name) => setDraft((d) => ({ ...d, name }))} hint={!draft.name.trim() ? "A clip needs a name — the old one is kept." : undefined} />
      </div>
      <ColorPicker value={st.color} onChange={(color) => setSettings({ color })} />

      <Section title="Tags">
        <TagEditor taxonomy={taxonomy} tags={draft.tags} onChange={(tags) => setDraft((d) => ({ ...d, tags }))} />
      </Section>

      <Section title="Trim & fades" description={`Plays ${formatDuration(effective)} of ${formatDuration(original.sourceDurationMs)}.`}>
        <Waveform
          clipId={original.id}
          sourceDurationMs={original.sourceDurationMs}
          trim={{ startMs: st.startMs, endMs: st.endMs }}
          fadeInMs={st.fadeInMs}
          fadeOutMs={st.fadeOutMs}
          color={st.color}
          onChange={(t) => setSettings({ startMs: t.startMs, endMs: t.endMs })}
        />
        <div className="grid-2">
          <Slider label="Fade in" min={CLIP_LIMITS.fadeMs.min} max={CLIP_LIMITS.fadeMs.max} step={5} value={st.fadeInMs} format={(v) => `${v} ms`} onChange={(fadeInMs) => setSettings({ fadeInMs })} />
          <Slider label="Fade out" min={CLIP_LIMITS.fadeMs.min} max={CLIP_LIMITS.fadeMs.max} step={5} value={st.fadeOutMs} format={(v) => `${v} ms`} onChange={(fadeOutMs) => setSettings({ fadeOutMs })} />
        </div>
      </Section>

      <Section title="Sound">
        <Slider label="Volume" min={CLIP_LIMITS.volumeDb.min} max={CLIP_LIMITS.volumeDb.max} step={0.5} value={st.volumeDb} format={(v) => formatDb(v)} onChange={(volumeDb) => setSettings({ volumeDb })} hint="Applied after loudness normalization." />
        <div className="grid-2">
          <Slider label="Speed" min={CLIP_LIMITS.speed.min} max={CLIP_LIMITS.speed.max} step={0.05} value={st.speed} format={(v) => `${v.toFixed(2)}×`} onChange={(speed) => setSettings({ speed })} />
          <Slider label="Pitch" min={CLIP_LIMITS.pitchSt.min} max={CLIP_LIMITS.pitchSt.max} step={0.5} value={st.pitchSt} format={(v) => formatSigned(v, " st", 1)} onChange={(pitchSt) => setSettings({ pitchSt })} />
        </div>
      </Section>

      <Section title="Playback">
        <div className="grid-2">
          <SelectField label="When triggered again" value={st.playbackMode} options={optionsOf(PLAYBACK_MODE_LABELS)} onChange={(playbackMode) => setSettings({ playbackMode })} />
          <SelectField label="Other playing clips" value={st.overlap} options={optionsOf(OVERLAP_LABELS)} onChange={(overlap) => setSettings({ overlap })} />
        </div>
        <Toggle label="Apply voice FX to this clip" checked={st.applyVoiceFx} onChange={(applyVoiceFx) => setSettings({ applyVoiceFx })} hint="Routes the clip through your active voice preset instead of straight to the mix." />
      </Section>

      <Section title="Content">
        <div className="grid-2">
          <SelectField label="Content rating" value={draft.contentRating} options={optionsOf(CONTENT_RATING_LABELS)} onChange={(contentRating) => setDraft((d) => ({ ...d, contentRating }))} />
          <SelectField label="Loudness" value={draft.loudnessProfile} options={optionsOf(LOUDNESS_LABELS)} onChange={(loudnessProfile) => setDraft((d) => ({ ...d, loudnessProfile }))} />
        </div>
        <Toggle
          label="Misleading in-game callout"
          checked={draft.misleading}
          onChange={(misleading) => setDraft((d) => ({ ...d, misleading }))}
          hint="Fake game sounds (spike plant, footsteps…). Hidden in competitive profiles unless you allow them."
        />
        {draft.loudnessProfile === "earRape" && <Badge tone="warn">Played through the limiter unless “allow loud clips” is on</Badge>}
      </Section>

      <Section title="Transcript">
        <TranscriptField
          clip={original}
          draft={draft}
          setDraft={setDraft}
          onTranscribed={(c) => {
            onSaved({ ...original, transcript: c.transcript });
            setDraft((d) => ({ ...d, transcript: c.transcript }));
          }}
        />
      </Section>

      <Section title="Source & license">
        <ProvenanceFields clip={original} draft={draft} setDraft={setDraft} />
        <ClipInfo clip={original} />
      </Section>
    </Drawer>
  );
}

/** Loads the clip being edited (`useLibrary.editingId`) and shows the editor. */
export function ClipEditor() {
  const editingId = useLibrary((s) => s.editingId);
  const fromPage = useLibrary((s) => (editingId ? s.page?.clips.find((c) => c.id === editingId) : undefined));
  const close = useLibrary((s) => s.openEditor);
  // Pinned copy: stays open even if a re-query drops the clip from the current page.
  const [original, setOriginal] = useState<Clip | null>(null);

  useEffect(() => {
    if (!editingId) {
      setOriginal(null);
      return;
    }
    const onPage = useLibrary.getState().page?.clips.find((c) => c.id === editingId);
    setOriginal(onPage ?? null);
    if (onPage) return;
    let live = true;
    void run(api.getClip(editingId), { errorPrefix: "Couldn't open clip" }).then((c) => {
      if (!live) return;
      if (c) setOriginal(c);
      else close(null);
    });
    return () => {
      live = false;
    };
  }, [editingId, close]);

  // Follow newer copies from the library (after a save, a favorite toggle…).
  useEffect(() => {
    if (fromPage) setOriginal((o) => (o && o.id === fromPage.id ? fromPage : o));
  }, [fromPage]);

  const clip = original?.id === editingId ? original : fromPage;
  if (!editingId || !clip) return null;
  return <Editor key={editingId} original={clip} onSaved={setOriginal} />;
}
