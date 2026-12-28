/**
 * Voice view (PRD FR-1.x, §12.1): FX toggle, hear-myself, hold-to-compare A/B, latency readout,
 * preset gallery, the preset editor and the AI voices teaser.
 */
import { useState } from "react";
import type { Preset } from "../../bindings";
import { Icon } from "../../components/Icon";
import { Badge, Toggle } from "../../components/controls";
import { useHold } from "../../hooks/hold";
import { formatAccelerator } from "../../lib/accelerator";
import { api } from "../../lib/api";
import { EFFECTS } from "../../lib/effects";
import { setActivePreset, setFxEnabled } from "../../store/actions";
import { useApp } from "../../store/app";
import { useData } from "../../store/data";
import { promptDialog } from "../../store/dialogs";
import { run } from "../../store/run";
import { PresetEditor } from "./PresetEditor";

function VoiceControls() {
  const voice = useApp((s) => s.state?.settings.voice);
  const monitorVoice = useApp((s) => s.state?.settings.audio.monitorVoice ?? false);
  const abKey = useApp((s) => s.state?.settings.hotkeys.abCompare ?? null);
  const engine = useApp((s) => s.state?.engine);
  const update = useApp((s) => s.updateSettings);
  const [comparing, setComparing] = useState(false);
  const hold = useHold(
    () => {
      setComparing(true);
      void run(api.setAbBypass(true));
    },
    () => {
      setComparing(false);
      void run(api.setAbBypass(false), { silent: true });
    },
  );
  if (!voice || !engine) return null;
  return (
    <div className="voice-controls card">
      <Toggle label="Voice FX" checked={voice.fxEnabled} onChange={(on) => void setFxEnabled(on)} hint="Off = teammates hear your clean voice (soundboard still works)." />
      <Toggle label="Hear myself" checked={monitorVoice} onChange={(on) => void update((d) => void (d.audio.monitorVoice = on))} hint="Monitor your processed voice in headphones." />
      <div className="ab">
        <button type="button" className={`btn ab-btn${comparing ? " active" : ""}`} aria-pressed={comparing} {...hold}>
          <Icon name="headphones" size={16} /> {comparing ? "Hearing dry voice…" : "Hold to compare (A/B)"}
        </button>
        <p className="hint">{abKey ? `Or hold ${formatAccelerator(abKey)}.` : "Hold to hear your unprocessed voice."}</p>
      </div>
      <div className="latency" aria-label="Latency">
        <span className="latency-value">{engine.estimatedLatencyMs.toFixed(0)} ms</span>
        <span className="hint">
          total · chain {engine.chainLatencyMs.toFixed(1)} ms
          {engine.xruns > 0 && ` · ${engine.xruns} dropouts`}
        </span>
        {!engine.running && <Badge tone="bad">Audio engine stopped</Badge>}
      </div>
    </div>
  );
}

function chainSummary(p: Preset): string {
  if (p.chain.effects.length === 0) return "Clean voice";
  return p.chain.effects.map((e) => EFFECTS[e.type].label).join(" → ");
}

function PresetCard({ preset, active, onEdit }: { preset: Preset; active: boolean; onEdit(): void }) {
  return (
    <li className={`preset-card card${active ? " active" : ""}`}>
      <button type="button" className="preset-main" aria-pressed={active} onClick={() => void setActivePreset(preset.id)} aria-label={`Use preset ${preset.name}`}>
        <span className="preset-emoji" aria-hidden="true">
          {preset.emoji}
        </span>
        <span className="preset-name">{preset.name}</span>
        <span className="preset-desc">{preset.description}</span>
        <span className="preset-chain">{chainSummary(preset)}</span>
      </button>
      <div className="preset-foot">
        {active && <Badge tone="accent">Active</Badge>}
        {!preset.builtin && <Badge>Custom</Badge>}
        <span className="spacer" />
        <button type="button" className="btn btn-sm" onClick={onEdit} aria-label={`${preset.builtin ? "Customize" : "Edit"} ${preset.name}`}>
          <Icon name="edit" size={14} /> {preset.builtin ? "Customize" : "Edit"}
        </button>
      </div>
    </li>
  );
}

function AiTeaser() {
  return (
    <div className="ai-teaser card" role="note">
      <span className="ai-emoji" aria-hidden="true">
        🤖
      </span>
      <div>
        <h3>
          AI voices <Badge tone="accent">v1.1 (GPU)</Badge>
        </h3>
        <p className="hint">Realistic voice conversion (RVC-style models) is coming in v1.1 for NVIDIA/AMD GPUs. The DSP presets above run on any PC with near-zero latency.</p>
      </div>
    </div>
  );
}

/** Voice view: FX toggle, hear-myself, A/B compare, latency, preset gallery and the preset editor. */
export function VoiceView() {
  const presets = useData((s) => s.presets);
  const loadPresets = useData((s) => s.loadPresets);
  const activeId = useApp((s) => s.state?.settings.voice.activePresetId ?? "");
  const [editingId, setEditingId] = useState<string | null>(null);
  const editing = editingId ? presets.find((p) => p.id === editingId) : undefined;
  const usable = presets.filter((p) => !p.requiresGpu);
  const builtin = usable.filter((p) => p.builtin);
  const custom = usable.filter((p) => !p.builtin);

  const createPreset = async () => {
    const name = await promptDialog({ title: "New voice preset", label: "Preset name", placeholder: "My voice", confirmLabel: "Create" });
    if (!name) return;
    const saved = await run(api.savePreset({ id: "", name, description: "", emoji: "🎛️", builtin: false, requiresGpu: false, chain: { effects: [], wet: 1, outputGainDb: 0 } }), { errorPrefix: "Couldn't create preset" });
    if (!saved) return;
    await loadPresets();
    setEditingId(saved.id);
  };

  return (
    <div className="view voice-view">
      <header className="view-head">
        <h1>Voice</h1>
        <button type="button" className="btn" onClick={() => void createPreset()}>
          <Icon name="plus" size={16} /> New preset
        </button>
      </header>
      <VoiceControls />
      {editing && <PresetEditor key={editing.id} preset={editing} onClose={() => setEditingId(null)} />}
      <h2 className="group-title">Presets</h2>
      <ul className="preset-grid" aria-label="Built-in presets">
        {builtin.map((p) => (
          <PresetCard key={p.id} preset={p} active={p.id === activeId} onEdit={() => setEditingId(p.id)} />
        ))}
      </ul>
      <h2 className="group-title">Your presets</h2>
      {custom.length === 0 ? (
        <p className="hint">Customize a built-in preset or create a new one — your presets show up here.</p>
      ) : (
        <ul className="preset-grid" aria-label="Your presets">
          {custom.map((p) => (
            <PresetCard key={p.id} preset={p} active={p.id === activeId} onEdit={() => setEditingId(p.id)} />
          ))}
        </ul>
      )}
      <AiTeaser />
    </div>
  );
}
