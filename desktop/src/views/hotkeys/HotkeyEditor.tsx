/**
 * Hotkey editor (PRD FR-5.x): trigger type (shortcut / double tap / chord) with key recorders,
 * profile scope, enable toggle, macro steps and live conflict warnings (`check_hotkey_conflicts`).
 */
import { useEffect, useState } from "react";
import type { Hotkey, HotkeyConflict, Trigger } from "../../bindings";
import { Icon } from "../../components/Icon";
import { Modal } from "../../components/overlay";
import { SelectField, Slider, TextField, Toggle } from "../../components/controls";
import { useDebouncedValue } from "../../hooks/timing";
import { formatTrigger, isValidAccelerator, triggerAccelerators } from "../../lib/accelerator";
import { api } from "../../lib/api";
import { convertTrigger, stepError } from "../../lib/macro";
import { useData } from "../../store/data";
import { confirmDialog } from "../../store/dialogs";
import { run } from "../../store/run";
import { useUi } from "../../store/ui";
import { KeyRecorder } from "./KeyRecorder";
import { StepEditor } from "./StepEditor";

/** Debounce before asking the core about conflicts, ms. */
export const CONFLICT_DEBOUNCE_MS = 200;

/** Reasons the hotkey can't be saved yet (empty = OK). */
export function hotkeyProblems(h: Hotkey): string[] {
  const out: string[] = [];
  const accs = triggerAccelerators(h.trigger);
  if (accs.some((a) => !a)) out.push(h.trigger.type === "chord" ? "Record both the leader and the second key" : "Record a shortcut");
  else if (accs.some((a) => !isValidAccelerator(a))) out.push("The shortcut isn't valid");
  if (h.steps.length === 0) out.push("Add at least one step");
  h.steps.forEach((s, i) => {
    const e = stepError(s);
    if (e) out.push(`Step ${i + 1}: ${e}`);
  });
  return out;
}

const TRIGGER_TYPES: { value: Trigger["type"]; label: string; hint: string }[] = [
  { value: "shortcut", label: "Shortcut", hint: "Press the keys once." },
  { value: "doubleTap", label: "Double tap", hint: "Tap the key twice quickly — lets you reuse a key without stealing single presses." },
  { value: "chord", label: "Chord", hint: "Press a leader key, then a second key (like F13 → 1)." },
];

const CONFLICT_TONE: Record<HotkeyConflict["kind"], "warn" | "bad"> = { sounder: "warn", gameBind: "warn", system: "warn", bareKey: "warn", unavailable: "bad" };

/** Conflict list for a draft hotkey (live, debounced). */
export function useConflicts(draft: Hotkey | null): HotkeyConflict[] {
  const key = draft ? JSON.stringify({ id: draft.id, trigger: draft.trigger, profileId: draft.profileId }) : "";
  const debounced = useDebouncedValue(key, CONFLICT_DEBOUNCE_MS);
  const [conflicts, setConflicts] = useState<HotkeyConflict[]>([]);
  useEffect(() => {
    if (!draft || !debounced || triggerAccelerators(draft.trigger).some((a) => !a)) {
      setConflicts([]);
      return;
    }
    let live = true;
    void run(api.checkHotkeyConflicts(draft), { silent: true }).then((c) => {
      if (live) setConflicts(c ?? []);
    });
    return () => {
      live = false;
    };
    // `draft` is read through the debounced key.
  }, [debounced]);
  return conflicts;
}

function TriggerFields({ trigger, onChange }: { trigger: Trigger; onChange(t: Trigger): void }) {
  switch (trigger.type) {
    case "shortcut":
      return <KeyRecorder label="Shortcut" value={trigger.accelerator} onChange={(accelerator) => onChange({ ...trigger, accelerator })} />;
    case "doubleTap":
      return (
        <>
          <KeyRecorder label="Key to double tap" value={trigger.accelerator} onChange={(accelerator) => onChange({ ...trigger, accelerator })} />
          <Slider label="Max gap between taps" min={150} max={600} step={10} value={trigger.windowMs} format={(v) => `${v} ms`} onChange={(windowMs) => onChange({ ...trigger, windowMs })} />
        </>
      );
    case "chord":
      return (
        <>
          <div className="chord">
            <KeyRecorder label="Leader key" value={trigger.leader} onChange={(leader) => onChange({ ...trigger, leader })} />
            <Icon name="chevronRight" size={16} />
            <KeyRecorder label="Then key" value={trigger.key} onChange={(key) => onChange({ ...trigger, key })} />
          </div>
          <Slider label="Time to press the second key" min={300} max={3000} step={50} value={trigger.timeoutMs} format={(v) => `${v} ms`} onChange={(timeoutMs) => onChange({ ...trigger, timeoutMs })} />
        </>
      );
  }
}

function ConflictList({ conflicts, hotkeys }: { conflicts: HotkeyConflict[]; hotkeys: Hotkey[] }) {
  const edit = useUi((s) => s.editHotkey);
  if (conflicts.length === 0) return null;
  return (
    <ul className="conflicts" aria-label="Conflicts" aria-live="polite">
      {conflicts.map((c, i) => {
        const other = c.hotkeyId ? hotkeys.find((h) => h.id === c.hotkeyId) : undefined;
        return (
          <li key={i} className={`conflict ${CONFLICT_TONE[c.kind]}`}>
            <Icon name="alert" size={14} /> <span>{c.message}</span>
            {other && (
              <button type="button" className="link-btn" onClick={() => edit(structuredClone(other))}>
                Edit “{other.name}”
              </button>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/** Props for {@link HotkeyEditor}. */
export interface HotkeyEditorProps {
  hotkey: Hotkey;
}

/** Modal editor for one hotkey or macro. */
export function HotkeyEditor({ hotkey }: HotkeyEditorProps) {
  const [draft, setDraft] = useState<Hotkey>(() => structuredClone(hotkey));
  const [busy, setBusy] = useState(false);
  const profiles = useData((s) => s.profiles);
  const hotkeys = useData((s) => s.hotkeys);
  const loadHotkeys = useData((s) => s.loadHotkeys);
  const close = useUi((s) => s.editHotkey);
  const conflicts = useConflicts(draft);
  const problems = hotkeyProblems(draft);
  const blocking = conflicts.some((c) => c.kind === "unavailable");
  const dirty = JSON.stringify(draft) !== JSON.stringify(hotkey);
  const isNew = hotkey.id === "";

  const save = async () => {
    setBusy(true);
    const saved = await run(api.saveHotkey(draft), { errorPrefix: "Couldn't save hotkey" });
    setBusy(false);
    if (!saved) return;
    await loadHotkeys();
    close(null);
  };

  const remove = async () => {
    if (!(await confirmDialog({ title: `Delete hotkey “${hotkey.name || formatTrigger(hotkey.trigger)}”?`, confirmLabel: "Delete", danger: true }))) return;
    const ok = await run(api.deleteHotkey(hotkey.id), { errorPrefix: "Couldn't delete hotkey" });
    if (ok === undefined) return;
    await loadHotkeys();
    close(null);
  };

  const requestClose = async () => {
    if (dirty && !(await confirmDialog({ title: "Discard hotkey changes?", confirmLabel: "Discard", danger: true }))) return;
    close(null);
  };

  return (
    <Modal
      wide
      title={isNew ? "New hotkey" : `Edit hotkey`}
      onClose={() => void requestClose()}
      footer={
        <>
          {!isNew && (
            <button type="button" className="btn btn-danger" disabled={busy} onClick={() => void remove()}>
              <Icon name="trash" size={16} /> Delete
            </button>
          )}
          <span className="spacer" />
          <button type="button" className="btn" onClick={() => void requestClose()}>
            Cancel
          </button>
          <button type="button" className="btn btn-primary" disabled={busy || problems.length > 0 || blocking} onClick={() => void save()}>
            {busy ? "Saving…" : "Save hotkey"}
          </button>
        </>
      }
    >
      <div className="grid-2">
        <TextField label="Name" value={draft.name} onChange={(name) => setDraft((d) => ({ ...d, name }))} placeholder="Defaults to the clip name" maxLength={80} />
        <SelectField
          label="Active in"
          value={draft.profileId ?? ""}
          options={[{ value: "", label: "All profiles" }, ...profiles.map((p) => ({ value: p.id, label: `${p.emoji} ${p.name} only` }))]}
          onChange={(v) => setDraft((d) => ({ ...d, profileId: v || null }))}
        />
      </div>
      <Toggle label="Enabled" checked={draft.enabled} onChange={(enabled) => setDraft((d) => ({ ...d, enabled }))} />

      <fieldset className="trigger">
        <legend>Trigger</legend>
        <div className="segmented" role="radiogroup" aria-label="Trigger type">
          {TRIGGER_TYPES.map((t) => (
            <button key={t.value} type="button" role="radio" aria-checked={draft.trigger.type === t.value} onClick={() => setDraft((d) => ({ ...d, trigger: convertTrigger(d.trigger, t.value) }))}>
              {t.label}
            </button>
          ))}
        </div>
        <p className="hint">{TRIGGER_TYPES.find((t) => t.value === draft.trigger.type)?.hint} Mouse side buttons (Mouse4/5) can be recorded too.</p>
        <TriggerFields trigger={draft.trigger} onChange={(trigger) => setDraft((d) => ({ ...d, trigger }))} />
        <ConflictList conflicts={conflicts} hotkeys={hotkeys} />
      </fieldset>

      <fieldset className="macro">
        <legend>Actions</legend>
        <StepEditor steps={draft.steps} onChange={(steps) => setDraft((d) => ({ ...d, steps }))} />
      </fieldset>

      {problems.length > 0 && (
        <ul className="problems" aria-label="Before saving">
          {problems.map((p) => (
            <li key={p}>{p}</li>
          ))}
        </ul>
      )}
    </Modal>
  );
}
