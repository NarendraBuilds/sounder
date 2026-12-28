/** The onboarding wizard's step bodies (PRD §12.3). Each step saves its choices as they're made. */
import { useEffect, useState } from "react";
import type { GateMode, HotkeyConflict, Profile } from "../../bindings";
import { Badge, SelectField, Toggle } from "../../components/controls";
import { Icon } from "../../components/Icon";
import { Meter } from "../../components/Meter";
import { formatAccelerator } from "../../lib/accelerator";
import { api } from "../../lib/api";
import { emptyQuery } from "../../lib/facets";
import { GATE_MODE_LABELS, optionsOf } from "../../lib/labels";
import { playClip, setActivePreset, setFxEnabled } from "../../store/actions";
import { useApp } from "../../store/app";
import { useData } from "../../store/data";
import { useMeters } from "../../store/live";
import { run } from "../../store/run";
import { useUi } from "../../store/ui";
import { ActivePairing } from "../deck/PairingPanel";
import { KeyRecorder } from "../hotkeys/KeyRecorder";
import { DefaultPlaybackWarning, deviceOptions, VirtualCableBanner } from "../settings/AudioPanel";
import type { Mutate } from "../settings/saver";

/** Save one settings edit right away. */
function save(mutate: Mutate): void {
  void useApp.getState().updateSettings(mutate);
}

/** Step 1: virtual audio cable. */
export function CableStep() {
  const devices = useApp((s) => s.devices);
  const audio = useApp((s) => s.state?.settings.audio);
  if (!devices || !audio) return <p className="hint">Looking for audio devices…</p>;
  return (
    <>
      <p>Sounder sends your changed voice and clips into a <strong>virtual microphone</strong>. Games and Discord then use that as their mic.</p>
      {devices.virtualCableInstalled ? (
        <p className="callout good">
          <Icon name="check" size={16} /> Virtual cable found{devices.suggestedVirtualOutput ? `: ${devices.suggestedVirtualOutput}` : ""}.
        </p>
      ) : (
        <VirtualCableBanner devices={devices} />
      )}
      <DefaultPlaybackWarning devices={devices} />
      <SelectField
        label="Send Sounder's output to"
        value={audio.virtualOutputDevice ?? ""}
        options={deviceOptions(
          devices.outputs.filter((d) => d.isVirtual),
          audio.virtualOutputDevice,
          devices.suggestedVirtualOutput ? `Auto (${devices.suggestedVirtualOutput})` : "Auto-detect",
        )}
        onChange={(v) => save((d) => void (d.audio.virtualOutputDevice = v || null))}
      />
    </>
  );
}

/** Step 2: microphone (with a live meter) and headphones. */
export function MicStep() {
  const devices = useApp((s) => s.devices);
  const audio = useApp((s) => s.state?.settings.audio);
  const meters = useMeters((s) => s.meters);
  if (!audio) return null;
  return (
    <>
      <SelectField label="Microphone" value={audio.inputDevice ?? ""} options={deviceOptions((devices?.inputs ?? []).filter((d) => !d.isVirtual), audio.inputDevice, "System default microphone")} onChange={(v) => save((d) => void (d.audio.inputDevice = v || null))} />
      <div className="meter-row">
        <span className="field-label">Say something</span>
        <Meter label="Microphone level" db={meters?.micRmsDb ?? -120} peakDb={meters?.micPeakDb} />
      </div>
      <Toggle label="Noise suppression" checked={audio.noiseSuppression} onChange={(v) => save((d) => void (d.audio.noiseSuppression = v))} hint="Removes keyboard clicks and fan noise." />
      <SelectField label="Headphones (to hear clips and yourself)" value={audio.monitorDevice ?? ""} options={deviceOptions((devices?.outputs ?? []).filter((d) => !d.isVirtual), audio.monitorDevice, "System default output")} onChange={(v) => save((d) => void (d.audio.monitorDevice = v || null))} />
      <Toggle label="Hear myself" checked={audio.monitorVoice} onChange={(v) => save((d) => void (d.audio.monitorVoice = v))} hint="Use headphones to avoid echo." />
      <p className="hint">Use a headset — laptop fans and speakers leak into the mic (there is no echo cancellation in v1.0).</p>
    </>
  );
}

/** Step 3: pick the game and show its voice-chat setup. */
export function GameStep({ profileId, onPick }: { profileId: string | null; onPick(id: string): void }) {
  const profiles = useData((s) => s.profiles);
  const gameInput = useApp((s) => s.devices?.suggestedGameInput ?? "CABLE Output (VB-Audio Virtual Cable)");
  const picked: Profile | undefined = profiles.find((p) => p.id === profileId);
  return (
    <>
      <p>Which game do you play most? Sounder switches profiles automatically when the game is in focus.</p>
      <ul className="choice-grid" role="radiogroup" aria-label="Game">
        {profiles.map((p) => (
          <li key={p.id}>
            <button type="button" role="radio" aria-checked={p.id === profileId} className={`choice${p.id === profileId ? " selected" : ""}`} onClick={() => onPick(p.id)}>
              <span aria-hidden="true">{p.emoji}</span> {p.name}
            </button>
          </li>
        ))}
      </ul>
      {picked && (
        <div className="callout" aria-live="polite">
          <p>
            In {picked.id === "pr_default" ? "your game and Discord" : picked.name}, set the voice chat <strong>input device</strong> to <strong>{gameInput}</strong>.
          </p>
          {picked.setupHint && <p className="hint">{picked.setupHint}</p>}
          {picked.competitive && <p className="hint">Competitive profile: misleading callouts are hidden and Sounder never presses game keys for you.</p>}
        </div>
      )}
    </>
  );
}

/** Step 4: starting voice preset. */
export function PresetStep() {
  const presets = useData((s) => s.presets);
  const voice = useApp((s) => s.state?.settings.voice);
  if (!voice) return null;
  const builtin = presets.filter((p) => p.builtin && !p.requiresGpu);
  return (
    <>
      <p>Pick a starting voice. You can fine-tune or build your own later in the Voice tab.</p>
      <ul className="choice-grid" role="radiogroup" aria-label="Voice preset">
        <li>
          <button type="button" role="radio" aria-checked={!voice.fxEnabled} className={`choice${!voice.fxEnabled ? " selected" : ""}`} onClick={() => void setFxEnabled(false)}>
            <span aria-hidden="true">🎙️</span> My normal voice
          </button>
        </li>
        {builtin.map((p) => {
          const on = voice.fxEnabled && voice.activePresetId === p.id;
          return (
            <li key={p.id}>
              <button
                type="button"
                role="radio"
                aria-checked={on}
                className={`choice${on ? " selected" : ""}`}
                title={p.description}
                onClick={async () => {
                  if (await setActivePreset(p.id)) await setFxEnabled(true);
                }}
              >
                <span aria-hidden="true">{p.emoji}</span> {p.name}
              </button>
            </li>
          );
        })}
      </ul>
    </>
  );
}

/** Step 5: how the mic opens, and the push-to-talk key. */
export function PttStep({ profileId }: { profileId: string | null }) {
  const audio = useApp((s) => s.state?.settings.audio);
  const ptt = useApp((s) => s.state?.settings.hotkeys.pushToTalk ?? null);
  const [conflicts, setConflicts] = useState<HotkeyConflict[]>([]);
  useEffect(() => {
    if (!ptt) {
      setConflicts([]);
      return;
    }
    let live = true;
    const probe = { id: "", name: "", enabled: true, profileId, trigger: { type: "shortcut" as const, accelerator: ptt }, steps: [{ type: "stopAll" as const }] };
    void run(api.checkHotkeyConflicts(probe), { silent: true }).then((c) => {
      // The PTT key itself is a global hotkey, so ignore it reporting against itself.
      if (live) setConflicts((c ?? []).filter((x) => x.hotkeyId !== null || x.kind !== "sounder"));
    });
    return () => {
      live = false;
    };
  }, [ptt, profileId]);
  if (!audio) return null;
  return (
    <>
      <SelectField<GateMode> label="When should your mic be on?" value={audio.gateMode} options={optionsOf(GATE_MODE_LABELS)} onChange={(v) => save((d) => void (d.audio.gateMode = v))} />
      {audio.gateMode === "sounderPtt" ? (
        <>
          <p className="hint">Recommended: set your game's voice chat to <strong>Open Mic</strong> and use Sounder's push-to-talk key — clips then reach teammates even when you aren't holding a key.</p>
          <KeyRecorder label="Push-to-talk key" value={ptt ?? ""} onChange={(acc) => save((d) => void (d.hotkeys.pushToTalk = acc || null))} />
          {ptt && <p className="hint">Hold {formatAccelerator(ptt)} to talk.</p>}
          {conflicts.map((c, i) => (
            <p key={i} className="conflict warn">
              <Icon name="alert" size={14} /> {c.message}
            </p>
          ))}
        </>
      ) : (
        <p className="hint">{audio.gateMode === "alwaysOpen" ? "Your mic stays open in Sounder; use your game's own push-to-talk." : "Your mic opens when you speak above the threshold (adjust it in Settings → Audio)."}</p>
      )}
    </>
  );
}

/** Step 6: optional phone deck pairing. */
export function DeckStep() {
  const pairing = useUi((s) => s.pairing);
  const begin = useUi((s) => s.beginPairing);
  const enabled = useApp((s) => s.state?.settings.deck.enabled ?? false);
  const paired = useApp((s) => s.state?.deck.pairedDevices.length ?? 0);
  if (pairing) return <ActivePairing pairing={pairing} />;
  return (
    <>
      <p>Use an Android phone as a touch soundboard next to your keyboard. This is optional — you can pair later from the Deck tab.</p>
      {paired > 0 && <Badge tone="good">{paired} device(s) paired</Badge>}
      {!enabled && <Toggle label="Enable the deck server" checked={enabled} onChange={(v) => save((d) => void (d.deck.enabled = v))} />}
      <button type="button" className="btn" disabled={!enabled} onClick={() => void begin()}>
        <Icon name="qr" size={16} /> Show pairing code
      </button>
    </>
  );
}

/** Step 7: summary and a test clip. */
export function DoneStep() {
  const state = useApp((s) => s.state);
  const devices = useApp((s) => s.devices);
  const presets = useData((s) => s.presets);
  const [testing, setTesting] = useState(false);
  if (!state) return null;
  const s = state.settings;
  const preset = presets.find((p) => p.id === s.voice.activePresetId);
  const playTest = async () => {
    setTesting(true);
    const page = await run(api.queryClips({ ...emptyQuery(), sort: "mostPlayed", limit: 1 }), { errorPrefix: "Couldn't find a clip" });
    const clip = page?.clips[0];
    if (clip) await playClip(clip.id, clip.name);
    setTesting(false);
  };
  const row = (ok: boolean, label: string, detail: string) => (
    <li className={ok ? "ok" : "todo"}>
      <Icon name={ok ? "check" : "alert"} size={14} /> <strong>{label}</strong> {detail}
    </li>
  );
  return (
    <>
      <ul className="checklist" aria-label="Setup summary">
        {row(Boolean(devices?.virtualCableInstalled) && state.engine.virtualOutputOk, "Virtual mic", devices?.virtualCableInstalled ? (state.engine.virtualOutputDevice ?? "ready") : "not installed yet")}
        {row(state.engine.inputOk, "Microphone", s.audio.inputDevice ?? "system default")}
        {row(true, "Voice", s.voice.fxEnabled ? (preset?.name ?? s.voice.activePresetId) : "normal voice")}
        {row(s.audio.gateMode !== "sounderPtt" || Boolean(s.hotkeys.pushToTalk), "Mic gate", s.audio.gateMode === "sounderPtt" ? (s.hotkeys.pushToTalk ? `push-to-talk on ${formatAccelerator(s.hotkeys.pushToTalk)}` : "no push-to-talk key set") : GATE_MODE_LABELS[s.audio.gateMode])}
        {row(true, "Deck", state.deck.pairedDevices.length ? `${state.deck.pairedDevices.length} paired` : "not paired (optional)")}
      </ul>
      <button type="button" className="btn" disabled={testing} onClick={() => void playTest()}>
        <Icon name="play" size={16} /> Play a test clip
      </button>
      <p className="hint">Join a voice channel or a custom game and ask a friend if they hear it. Panic ({s.hotkeys.panic ? formatAccelerator(s.hotkeys.panic) : "the red button"}) silences everything instantly.</p>
    </>
  );
}
