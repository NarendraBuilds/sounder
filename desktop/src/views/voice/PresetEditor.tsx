/**
 * Preset editor (PRD FR-1.x): add/remove/reorder effect blocks, tweak parameters, wet/dry and
 * output gain. Every change is auditioned live (debounced `audition_chain`); closing reverts to
 * the active preset (`audition_chain(null)`). Built-in presets can only be saved as a copy.
 */
import { useEffect, useRef, useState } from "react";
import type { ChainSpec, Preset } from "../../bindings";
import { Icon } from "../../components/Icon";
import { Slider, TextField } from "../../components/controls";
import { api } from "../../lib/api";
import { chainOps, EFFECT_TYPES, EFFECTS, summarizeEffect, type EffectType } from "../../lib/effects";
import { formatDb } from "../../lib/format";
import { firstGrapheme } from "../../lib/labels";
import { setActivePreset } from "../../store/actions";
import { useApp } from "../../store/app";
import { useData } from "../../store/data";
import { confirmDialog, promptDialog } from "../../store/dialogs";
import { run } from "../../store/run";
import { toast } from "../../store/toasts";
import { ParamControl } from "./ParamControls";

/** Debounce for live auditioning, ms. */
export const AUDITION_DEBOUNCE_MS = 120;

function EffectCard({ index, count, chain, onChange }: { index: number; count: number; chain: ChainSpec; onChange(c: ChainSpec): void }) {
  const effect = chain.effects[index]!;
  const meta = EFFECTS[effect.type];
  const [open, setOpen] = useState(true);
  return (
    <li className="fx-block card">
      <header className="fx-head">
        <button type="button" className="fx-title" aria-expanded={open} onClick={() => setOpen(!open)}>
          <Icon name={open ? "chevronDown" : "chevronRight"} size={14} />
          <span aria-hidden="true">{meta.emoji}</span> {meta.label}
          <span className="fx-summary">{summarizeEffect(effect)}</span>
        </button>
        <div className="fx-actions">
          <button type="button" className="icon-btn" aria-label={`Move ${meta.label} up`} disabled={index === 0} onClick={() => onChange(chainOps.move(chain, index, index - 1))}>
            <Icon name="arrowUp" size={14} />
          </button>
          <button type="button" className="icon-btn" aria-label={`Move ${meta.label} down`} disabled={index === count - 1} onClick={() => onChange(chainOps.move(chain, index, index + 1))}>
            <Icon name="arrowDown" size={14} />
          </button>
          <button type="button" className="icon-btn danger" aria-label={`Remove ${meta.label}`} onClick={() => onChange(chainOps.remove(chain, index))}>
            <Icon name="trash" size={14} />
          </button>
        </div>
      </header>
      {open && (
        <div className="fx-params" role="group" aria-label={`${meta.label} parameters`}>
          <p className="hint">{meta.description}</p>
          {meta.params.map((p) => (
            <ParamControl key={p.key} param={p} effect={effect} onChange={(e) => onChange(chainOps.update(chain, index, e))} />
          ))}
        </div>
      )}
    </li>
  );
}

function AddEffect({ onAdd }: { onAdd(type: EffectType): void }) {
  return (
    <label className="add-fx">
      <span className="sr-only">Add effect</span>
      <select
        aria-label="Add effect"
        value=""
        onChange={(e) => {
          const t = e.currentTarget.value as EffectType;
          if (t) onAdd(t);
        }}
      >
        <option value="">＋ Add effect…</option>
        {EFFECT_TYPES.map((t) => (
          <option key={t} value={t}>
            {EFFECTS[t].emoji} {EFFECTS[t].label}
          </option>
        ))}
      </select>
    </label>
  );
}

/** Props for {@link PresetEditor}. */
export interface PresetEditorProps {
  preset: Preset;
  onClose(): void;
}

/** Preset editor: effect chain with live audition, latency and save/save-as. */
export function PresetEditor({ preset, onClose }: PresetEditorProps) {
  const [draft, setDraft] = useState<Preset>(() => structuredClone(preset));
  const [latency, setLatency] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const loadPresets = useData((s) => s.loadPresets);
  const fxOff = useApp((s) => s.state?.settings.voice.fxEnabled === false);
  const dirty = JSON.stringify(draft) !== JSON.stringify(preset);
  const closed = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const chainNow = useRef(draft.chain);
  chainNow.current = draft.chain;
  // The backend runs each audition call on a blocking thread, so two in-flight calls can finish in
  // either order. Chaining them here keeps the order: the closing revert always lands last.
  const pending = useRef<Promise<unknown>>(Promise.resolve());
  const inOrder = <T,>(call: () => Promise<T>): Promise<T> => {
    const next = pending.current.then(call, call);
    pending.current = next.catch(() => undefined);
    return next;
  };

  const send = (chain: ChainSpec) => {
    void inOrder(() => run(api.auditionChain(chain), { errorPrefix: "Couldn't audition chain" })).then((ms) => {
      if (ms !== undefined && !closed.current) setLatency(ms);
    });
  };
  const stopAudition = () => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    void inOrder(() => run(api.auditionChain(null), { silent: true }));
  };

  /** Debounced live audition (a pending call is dropped, not flushed, when the editor closes). */
  const audition = (chain: ChainSpec) => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      timer.current = null;
      if (!closed.current) send(chain);
    }, AUDITION_DEBOUNCE_MS);
  };

  // Start auditioning the opened preset; revert to the active preset when the editor goes away.
  // A hidden window (closed to the tray) stops auditioning; showing it again resumes with the draft.
  useEffect(() => {
    closed.current = false;
    send(preset.chain);
    const onVisibility = () => {
      if (closed.current) return;
      if (document.visibilityState === "hidden") stopAudition();
      else send(chainNow.current);
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      closed.current = true;
      document.removeEventListener("visibilitychange", onVisibility);
      stopAudition();
    };
  }, [preset.id]);

  const setChain = (chain: ChainSpec) => {
    setDraft((d) => ({ ...d, chain }));
    audition(chain);
  };

  const revert = () => {
    setDraft(structuredClone(preset));
    audition(preset.chain);
  };

  const persist = async (p: Preset, success: string): Promise<Preset | undefined> => {
    setBusy(true);
    const saved = await run(api.savePreset(p), { errorPrefix: "Couldn't save preset", success });
    setBusy(false);
    if (saved) await loadPresets();
    return saved;
  };

  const save = async () => {
    if (draft.builtin) return saveAs();
    const saved = await persist(draft, `Saved “${draft.name}”`);
    if (saved) setDraft(structuredClone(saved));
  };

  const saveAs = async () => {
    const name = await promptDialog({ title: "Save as new preset", label: "Preset name", value: draft.builtin ? `${draft.name} (custom)` : `${draft.name} copy`, confirmLabel: "Save preset" });
    if (!name) return;
    const saved = await persist({ ...draft, id: "", name, builtin: false, requiresGpu: false }, `Saved “${name}”`);
    if (saved) {
      await setActivePreset(saved.id);
      onClose();
    }
  };

  const remove = async () => {
    if (!(await confirmDialog({ title: `Delete “${preset.name}”?`, message: "This preset will be removed. Hotkeys that switch to it will stop working.", confirmLabel: "Delete", danger: true }))) return;
    const ok = await run(api.deletePreset(preset.id), { errorPrefix: "Couldn't delete preset" });
    if (ok === undefined) return;
    toast("info", `Deleted “${preset.name}”`);
    // Profiles that used it now keep the current preset instead.
    await Promise.all([loadPresets(), useData.getState().loadProfiles()]);
    onClose();
  };

  const requestClose = async () => {
    if (dirty && !(await confirmDialog({ title: "Discard preset changes?", confirmLabel: "Discard", danger: true }))) return;
    onClose();
  };

  const chain = draft.chain;
  return (
    <section className="preset-editor card" aria-label={`Edit preset ${preset.name}`}>
      <header className="section-head">
        <h2>
          <span aria-hidden="true">{draft.emoji}</span> {preset.builtin ? `Customize “${preset.name}”` : `Edit “${preset.name}”`}
        </h2>
        <div className="section-actions">
          <span className="badge badge-accent" title="Algorithmic latency of this chain" aria-live="polite">
            {latency === null ? "…" : `${latency.toFixed(1)} ms`}
          </span>
          <button type="button" className="icon-btn" aria-label="Close preset editor" onClick={() => void requestClose()}>
            <Icon name="close" />
          </button>
        </div>
      </header>
      <p className="hint">Changes are live while you edit — talk to hear them (turn on “Hear myself”). Close to go back to the active preset.</p>
      {fxOff && (
        <p className="callout" role="note">
          Voice FX is off, but this chain is on while the editor is open so you can hear your edits — and so can your teammates. Closing the editor turns it off
          again.
        </p>
      )}

      {!preset.builtin && (
        <div className="editor-top">
          <div className="field emoji-field">
            <label htmlFor="preset-emoji">Emoji</label>
            <input
              id="preset-emoji"
              className="emoji-input"
              value={draft.emoji}
              onChange={(e) => {
                const g = firstGrapheme(e.currentTarget.value.replace(draft.emoji, "")) || firstGrapheme(e.currentTarget.value);
                if (g) setDraft((d) => ({ ...d, emoji: g }));
              }}
            />
          </div>
          <TextField label="Name" value={draft.name} onChange={(name) => setDraft((d) => ({ ...d, name }))} maxLength={60} />
        </div>
      )}
      {!preset.builtin && <TextField label="Description" value={draft.description} onChange={(description) => setDraft((d) => ({ ...d, description }))} maxLength={200} />}

      <ol className="fx-chain" aria-label="Effect chain">
        {chain.effects.map((_, i) => (
          <EffectCard key={`${i}-${chain.effects[i]!.type}`} index={i} count={chain.effects.length} chain={chain} onChange={setChain} />
        ))}
        {chain.effects.length === 0 && <li className="empty small">No effects — your voice passes through unchanged.</li>}
      </ol>
      <AddEffect onAdd={(t) => setChain(chainOps.add(chain, t))} />

      <div className="grid-2">
        <Slider label="Wet / dry" min={0} max={1} step={0.01} value={chain.wet} format={(v) => `${Math.round(v * 100)}% wet`} onChange={(wet) => setChain({ ...chain, wet })} />
        <Slider label="Output gain" min={-24} max={12} step={0.5} value={chain.outputGainDb} format={(v) => formatDb(v)} onChange={(outputGainDb) => setChain({ ...chain, outputGainDb })} />
      </div>

      <footer className="row-gap end">
        {!preset.builtin && (
          <button type="button" className="btn btn-danger" disabled={busy} onClick={() => void remove()}>
            <Icon name="trash" size={16} /> Delete
          </button>
        )}
        <span className="spacer" />
        <button type="button" className="btn" disabled={busy || !dirty} onClick={revert}>
          Revert
        </button>
        <button type="button" className="btn" disabled={busy} onClick={() => void saveAs()}>
          Save as new…
        </button>
        {!preset.builtin && (
          <button type="button" className="btn btn-primary" disabled={busy || !dirty || !draft.name.trim()} onClick={() => void save()}>
            Save
          </button>
        )}
      </footer>
    </section>
  );
}
