/** Macro step builder: one editor row per `MacroStep` variant, plus add/reorder/remove. */
import type { MacroStep } from "../../bindings";
import { ClipPicker } from "../../components/ClipPicker";
import { Icon } from "../../components/Icon";
import { SelectField, Slider, TextField, Toggle } from "../../components/controls";
import { deckPageOptions } from "../../lib/deckPages";
import { formatDb } from "../../lib/format";
import { defaultStep, MACRO_STEP_TYPES, MACRO_STEPS, stepError, type MacroStepType } from "../../lib/macro";
import { useApp } from "../../store/app";
import { useData } from "../../store/data";

/** Fields for one step. */
function StepFields({ step, onChange }: { step: MacroStep; onChange(s: MacroStep): void }) {
  const presets = useData((s) => s.presets);
  const collections = useData((s) => s.collections);
  const agents = useData((s) => s.agents);
  const deck = useApp((s) => s.state?.settings.deck);
  switch (step.type) {
    case "playClip":
    case "stopClip":
      return <ClipPicker label="Clip" value={step.clipId} onChange={(clipId) => onChange({ ...step, clipId })} />;
    case "playRandom": {
      const options = [{ value: "", label: "Choose a collection…", disabled: true }, ...collections.map((c) => ({ value: c.id, label: `${c.emoji} ${c.name}` }))];
      return <SelectField label="Collection" value={step.collectionId} options={options} onChange={(collectionId) => onChange({ ...step, collectionId })} />;
    }
    case "setPreset": {
      const options = [{ value: "", label: "Choose a preset…", disabled: true }, ...presets.filter((p) => !p.requiresGpu).map((p) => ({ value: p.id, label: `${p.emoji} ${p.name}` }))];
      return <SelectField label="Preset" value={step.presetId} options={options} onChange={(presetId) => onChange({ ...step, presetId })} />;
    }
    case "setFx":
      return <Toggle label={step.enabled ? "Turn FX on" : "Turn FX off"} checked={step.enabled} onChange={(enabled) => onChange({ ...step, enabled })} />;
    case "setSoundboardVolume":
      return <Slider label="Soundboard volume" min={-60} max={12} step={0.5} value={step.db} format={(v) => formatDb(v)} onChange={(db) => onChange({ ...step, db })} />;
    case "adjustSoundboardVolume":
      return <Slider label="Change by" min={-24} max={24} step={0.5} value={step.deltaDb} format={(v) => formatDb(v)} onChange={(deltaDb) => onChange({ ...step, deltaDb })} />;
    case "wait":
      return <Slider label="Wait" min={0} max={5000} step={50} value={Math.min(5000, step.ms)} format={(v) => `${v} ms`} onChange={(ms) => onChange({ ...step, ms })} />;
    case "switchDeckPage": {
      const pages = deckPageOptions(collections, agents, { favoritesPage: deck?.favoritesPage ?? true, agentPages: deck?.agentPages ?? true });
      const known = pages.some((p) => p.id === step.pageId);
      return (
        <div className="grid-2">
          <SelectField
            label="Deck page"
            value={known ? step.pageId : "__custom"}
            options={[...pages.map((p) => ({ value: p.id, label: p.label })), { value: "__custom", label: "Other (type an id)…" }]}
            onChange={(pageId) => onChange({ ...step, pageId: pageId === "__custom" ? "" : pageId })}
          />
          {!known && <TextField label="Page id" value={step.pageId} onChange={(pageId) => onChange({ ...step, pageId })} placeholder="agent:jett" />}
        </div>
      );
    }
    default:
      return <p className="hint">{MACRO_STEPS[step.type].description}</p>;
  }
}

/** Props for {@link StepEditor}. */
export interface StepEditorProps {
  steps: MacroStep[];
  onChange(steps: MacroStep[]): void;
}

/** Editable, reorderable list of macro steps. */
export function StepEditor({ steps, onChange }: StepEditorProps) {
  const presetId = useApp((s) => s.state?.settings.voice.activePresetId);
  const set = (i: number, s: MacroStep) => onChange(steps.map((x, j) => (j === i ? s : x)));
  const move = (i: number, to: number) => {
    if (to < 0 || to >= steps.length) return;
    const next = [...steps];
    const [s] = next.splice(i, 1);
    next.splice(to, 0, s!);
    onChange(next);
  };
  return (
    <div className="steps">
      <ol className="step-list" aria-label="Macro steps">
        {steps.map((s, i) => {
          const err = stepError(s);
          return (
            <li key={i} className={`step card${err ? " invalid" : ""}`}>
              <div className="step-head">
                <span className="step-num" aria-hidden="true">
                  {i + 1}
                </span>
                <SelectField<MacroStepType>
                  label={`Step ${i + 1} action`}
                  value={s.type}
                  options={MACRO_STEP_TYPES.map((t) => ({ value: t, label: `${MACRO_STEPS[t].emoji} ${MACRO_STEPS[t].label}` }))}
                  onChange={(t) => set(i, defaultStep(t, { presetId, clipId: s.type === "playClip" || s.type === "stopClip" ? s.clipId : undefined }))}
                />
                <div className="step-actions">
                  <button type="button" className="icon-btn" aria-label={`Move step ${i + 1} up`} disabled={i === 0} onClick={() => move(i, i - 1)}>
                    <Icon name="arrowUp" size={14} />
                  </button>
                  <button type="button" className="icon-btn" aria-label={`Move step ${i + 1} down`} disabled={i === steps.length - 1} onClick={() => move(i, i + 1)}>
                    <Icon name="arrowDown" size={14} />
                  </button>
                  <button type="button" className="icon-btn danger" aria-label={`Remove step ${i + 1}`} onClick={() => onChange(steps.filter((_, j) => j !== i))}>
                    <Icon name="trash" size={14} />
                  </button>
                </div>
              </div>
              <StepFields step={s} onChange={(n) => set(i, n)} />
              {err && (
                <p className="field-error">
                  {err}
                </p>
              )}
            </li>
          );
        })}
      </ol>
      {steps.length === 0 && <p className="hint">Add at least one step.</p>}
      <label className="add-step">
        <span className="sr-only">Add step</span>
        <select
          aria-label="Add step"
          value=""
          onChange={(e) => {
            const t = e.currentTarget.value as MacroStepType;
            if (t) onChange([...steps, defaultStep(t, { presetId })]);
          }}
        >
          <option value="">＋ Add step…</option>
          {MACRO_STEP_TYPES.map((t) => (
            <option key={t} value={t}>
              {MACRO_STEPS[t].emoji} {MACRO_STEPS[t].label}
            </option>
          ))}
        </select>
      </label>
    </div>
  );
}
