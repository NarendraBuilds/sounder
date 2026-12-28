/**
 * Top bar: profile chip, voice FX toggle + active preset, mic mute, PTT/gate indicator,
 * meters, Stop all and Panic (PRD §12.1).
 */
import { Icon } from "../components/Icon";
import { Meter } from "../components/Meter";
import { useHold } from "../hooks/hold";
import { api } from "../lib/api";
import { formatAccelerator } from "../lib/accelerator";
import { panic, setFxEnabled, setMicMuted, stopAll } from "../store/actions";
import { useApp } from "../store/app";
import { findPreset, useData } from "../store/data";
import { useMeters } from "../store/live";
import { run } from "../store/run";
import { useUi } from "../store/ui";
import { useUpdates } from "../store/updates";
import { ProfileChip } from "./ProfileChip";

/** Gate label per mode. */
const GATE_LABEL = { sounderPtt: "Push-to-talk", alwaysOpen: "Open mic", voiceActivity: "Voice activity" } as const;

function FxControl() {
  const voice = useApp((s) => s.state?.settings.voice);
  const presets = useData((s) => s.presets);
  const setView = useUi((s) => s.setView);
  if (!voice) return null;
  const preset = findPreset(presets, voice.activePresetId);
  return (
    <div className="fx-control">
      <button
        type="button"
        role="switch"
        aria-checked={voice.fxEnabled}
        className={`fx-toggle${voice.fxEnabled ? " on" : ""}`}
        onClick={() => void setFxEnabled(!voice.fxEnabled)}
        title="Voice changer on/off"
      >
        <Icon name="sparkles" />
        <span>FX {voice.fxEnabled ? "on" : "off"}</span>
      </button>
      <button type="button" className="preset-link" onClick={() => setView("voice")} title="Change voice preset">
        <span aria-hidden="true">{preset?.emoji ?? "🎙️"}</span>
        <span className="preset-link-name">{preset?.name ?? "No preset"}</span>
      </button>
    </div>
  );
}

function MicControl() {
  const muted = useApp((s) => s.state?.settings.audio.micMuted ?? false);
  return (
    <button
      type="button"
      className={`icon-btn mic-btn${muted ? " muted" : ""}`}
      aria-pressed={muted}
      aria-label={muted ? "Unmute microphone" : "Mute microphone"}
      title={muted ? "Mic muted" : "Mic live"}
      onClick={() => void setMicMuted(!muted)}
    >
      <Icon name={muted ? "micOff" : "mic"} />
    </button>
  );
}

function GateIndicator() {
  const audio = useApp((s) => s.state?.settings.audio);
  const ptt = useApp((s) => s.state?.settings.hotkeys.pushToTalk ?? null);
  const gateOpen = useMeters((s) => s.meters?.gateOpen ?? false);
  const hold = useHold(
    () => void run(api.setPtt(true)),
    () => void run(api.setPtt(false), { silent: true }),
  );
  if (!audio) return null;
  const open = gateOpen && !audio.micMuted;
  return (
    <div className="gate">
      <span className={`gate-dot${open ? " open" : ""}`} aria-hidden="true" />
      <span className="gate-text" aria-live="off">
        {GATE_LABEL[audio.gateMode]}
        <span className="sr-only">{open ? " — mic open" : " — mic closed"}</span>
      </span>
      {audio.gateMode === "sounderPtt" && (
        <button
          type="button"
          className="btn btn-sm ptt-btn"
          title={ptt ? `Hold to talk (or hold ${formatAccelerator(ptt)})` : "Hold to talk"}
          {...hold}
        >
          Hold to talk
        </button>
      )}
    </div>
  );
}

function LiveMeters() {
  const meters = useMeters((s) => s.meters);
  const vad = useApp((s) => (s.state?.settings.audio.gateMode === "voiceActivity" ? s.state.settings.audio.vadThresholdDb : undefined));
  return (
    <div className="top-meters">
      <div className="top-meter">
        <span className="top-meter-label">Mic</span>
        <Meter label="Mic level" compact db={meters?.micRmsDb ?? -120} peakDb={meters?.micPeakDb} markerDb={vad} />
      </div>
      <div className="top-meter">
        <span className="top-meter-label">Out</span>
        <Meter label="Virtual mic output" compact db={meters?.outputPeakDb ?? -120} />
      </div>
      {meters && meters.limiterReductionDb > 0.5 && (
        <span className="badge badge-warn" title="Limiter is reducing gain">
          LIM −{meters.limiterReductionDb.toFixed(1)}
        </span>
      )}
      {meters && meters.dspLoad > 0.9 && (
        <span className="badge badge-bad" title="DSP overload: try a larger buffer or a lighter preset">
          DSP {Math.round(meters.dspLoad * 100)}%
        </span>
      )}
    </div>
  );
}

/** Shown once a check found a newer release; opens Settings → Interface & About to install it. */
function UpdateButton() {
  const update = useUpdates((s) => s.update);
  const installing = useUpdates((s) => s.status === "installing");
  const openSettings = useUi((s) => s.openSettings);
  if (!update) return null;
  return (
    <button type="button" className="btn btn-sm update-pill" onClick={() => openSettings("ui")} title={`Sounder ${update.version} is available: see what's new and install it`}>
      <Icon name="download" /> {installing ? "Updating…" : `Update to ${update.version}`}
    </button>
  );
}

/** Top bar: profile chip, voice FX toggle and preset, mic mute, gate indicator, meters, update notice, Stop all and Panic. */
export function TopBar() {
  const hotkeys = useApp((s) => s.state?.settings.hotkeys);
  return (
    <header className="topbar">
      <ProfileChip />
      <FxControl />
      <MicControl />
      <GateIndicator />
      <LiveMeters />
      <div className="topbar-actions">
        <UpdateButton />
        <button
          type="button"
          className="btn"
          onClick={() => void stopAll()}
          title={hotkeys?.stopAll ? `Stop all clips (${formatAccelerator(hotkeys.stopAll)})` : "Stop all clips"}
        >
          <Icon name="stop" /> Stop all
        </button>
        <button
          type="button"
          className="btn btn-danger"
          onClick={() => void panic()}
          title={hotkeys?.panic ? `Panic: stop everything, bypass voice FX and silence clips until you play another one (${formatAccelerator(hotkeys.panic)})` : "Panic: stop everything, bypass voice FX and silence clips until you play another one"}
        >
          <Icon name="panic" /> Panic
        </button>
      </div>
    </header>
  );
}
