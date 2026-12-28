/** Settings → Audio: devices (with the VB-CABLE banner), mic & gate, mix levels, safety and buffering. */
import { useEffect, useState } from "react";
import type { AudioDeviceInfo, AudioDevices, EngineStatus, GateMode } from "../../bindings";
import { Badge, Section, SelectField, Slider, Toggle } from "../../components/controls";
import { Icon } from "../../components/Icon";
import { useDebouncedCallback } from "../../hooks/timing";
import { api } from "../../lib/api";
import { formatDb } from "../../lib/format";
import { GATE_MODE_LABELS, optionsOf } from "../../lib/labels";
import { openExternal } from "../../lib/platform";
import { setVolume } from "../../store/actions";
import { useApp } from "../../store/app";
import { run } from "../../store/run";
import { useSettingsSaver } from "./saver";

/** Select options for a device setting (`""` = default / auto). Keeps a saved but missing device visible. */
export function deviceOptions(devices: readonly AudioDeviceInfo[], current: string | null, defaultLabel: string): { value: string; label: string }[] {
  const out = [{ value: "", label: defaultLabel }];
  for (const d of devices) out.push({ value: d.name, label: `${d.name}${d.isDefault ? " (default)" : ""}${d.isVirtual ? " — virtual" : ""}` });
  if (current && !devices.some((d) => d.name === current)) out.push({ value: current, label: `${current} (not connected)` });
  return out;
}

/**
 * The Windows default playback device when it is the endpoint Sounder sends to (`target`), or `null`.
 *
 * Only that case leaks desktop audio into Sounder's virtual mic. Other "virtual" defaults (HyperX
 * Virtual Surround, Sonic Studio Virtual Mixer, a different cable) are ordinary headphones to Sounder.
 */
export function virtualDefaultOutput(devices: AudioDevices, target: string | null): AudioDeviceInfo | null {
  if (!target) return null;
  return devices.outputs.find((d) => d.isDefault && d.name === target) ?? null;
}

/**
 * Shown when the cable Sounder sends to is the Windows default playback device: game and desktop
 * audio then play into the virtual mic, so teammates hear them (and you don't).
 */
export function DefaultPlaybackWarning({ devices }: { devices: AudioDevices }) {
  const target = useApp((s) => s.state?.engine.virtualOutputDevice ?? s.state?.settings.audio.virtualOutputDevice ?? null) ?? devices.suggestedVirtualOutput;
  const device = virtualDefaultOutput(devices, target);
  if (!device) return null;
  return (
    <div className="callout warn banner" role="alert">
      <Icon name="alert" size={18} />
      <div>
        <p>
          <strong>“{device.name}” is your Windows default playback device.</strong> Game, Discord and desktop audio go into your virtual mic, so teammates hear
          them and you don’t. In Windows Sound settings → Output, choose your headphones as the default device.
        </p>
        <div className="row">
          <button type="button" className="btn" onClick={() => void run(api.openSoundSettings(), { errorPrefix: "Couldn't open sound settings" })}>
            Windows sound settings <Icon name="external" size={16} />
          </button>
        </div>
      </div>
    </div>
  );
}

/** Shown when no virtual cable driver is installed. */
export function VirtualCableBanner({ devices }: { devices: AudioDevices }) {
  const loadDevices = useApp((s) => s.loadDevices);
  if (devices.virtualCableInstalled) return null;
  return (
    <div className="callout warn banner" role="alert">
      <Icon name="alert" size={18} />
      <div>
        <p>
          <strong>No virtual audio cable found.</strong> Sounder needs one (VB-CABLE is free) so games and Discord can hear your voice and clips.
        </p>
        <div className="row">
          <button type="button" className="btn btn-primary" onClick={() => void openExternal(devices.virtualCableDownloadUrl)}>
            <Icon name="external" size={16} /> Get VB-CABLE
          </button>
          <button type="button" className="btn" onClick={() => void loadDevices()}>
            <Icon name="refresh" size={16} /> I installed it — re-scan
          </button>
        </div>
      </div>
    </div>
  );
}

function EngineSummary({ engine }: { engine: EngineStatus }) {
  const ok = (v: boolean, label: string) => <Badge tone={v ? "good" : "bad"}>{`${label}: ${v ? "OK" : "not working"}`}</Badge>;
  return (
    <div className="engine-summary" aria-label="Audio engine status">
      <div className="chips small">
        <Badge tone={engine.running ? "good" : "bad"}>{engine.running ? "Engine running" : "Engine stopped"}</Badge>
        {ok(engine.inputOk, "Mic")}
        {ok(engine.virtualOutputOk, "Virtual mic")}
        {ok(engine.monitorOk, "Monitor")}
        <Badge>≈ {Math.round(engine.estimatedLatencyMs)} ms latency</Badge>
        {engine.xruns > 0 && <Badge tone="warn">{engine.xruns} dropouts</Badge>}
      </div>
      {engine.lastError && (
        <p className="field-error" role="alert">
          {engine.lastError}
        </p>
      )}
    </div>
  );
}

function DevicesSection() {
  const audio = useApp((s) => s.state?.settings.audio);
  const engine = useApp((s) => s.state?.engine);
  const devices = useApp((s) => s.devices);
  const loadDevices = useApp((s) => s.loadDevices);
  const { save } = useSettingsSaver();
  const [restarting, setRestarting] = useState(false);
  useEffect(() => {
    void loadDevices();
  }, [loadDevices]);
  if (!audio || !engine) return null;
  const restart = async () => {
    setRestarting(true);
    const status = await run(api.restartAudio(), { errorPrefix: "Couldn't restart audio" });
    setRestarting(false);
    if (status) await useApp.getState().load();
  };
  const outputs = devices?.outputs ?? [];
  return (
    <Section
      title="Devices"
      actions={
        <>
          <button type="button" className="btn btn-sm" onClick={() => void loadDevices()}>
            <Icon name="refresh" size={14} /> Re-scan
          </button>
          <button type="button" className="btn btn-sm" disabled={restarting} onClick={() => void restart()}>
            {restarting ? "Restarting…" : "Restart audio"}
          </button>
          <button type="button" className="btn btn-sm" onClick={() => void run(api.openSoundSettings(), { errorPrefix: "Couldn't open sound settings" })}>
            Windows sound settings <Icon name="external" size={12} />
          </button>
        </>
      }
    >
      {devices && <VirtualCableBanner devices={devices} />}
      {devices && <DefaultPlaybackWarning devices={devices} />}
      <SelectField label="Microphone" value={audio.inputDevice ?? ""} options={deviceOptions(devices?.inputs ?? [], audio.inputDevice, "System default microphone")} onChange={(v) => void save((d) => void (d.audio.inputDevice = v || null))} />
      <SelectField
        label="Virtual mic (send to games / Discord)"
        value={audio.virtualOutputDevice ?? ""}
        options={deviceOptions(
          [...outputs].sort((a, b) => Number(b.isVirtual) - Number(a.isVirtual)),
          audio.virtualOutputDevice,
          devices?.suggestedVirtualOutput ? `Auto (${devices.suggestedVirtualOutput})` : "Auto-detect",
        )}
        onChange={(v) => void save((d) => void (d.audio.virtualOutputDevice = v || null))}
        hint={devices?.suggestedGameInput ? `In your game and Discord, select “${devices.suggestedGameInput}” as the microphone.` : undefined}
      />
      <SelectField label="Headphones (monitor)" value={audio.monitorDevice ?? ""} options={deviceOptions(outputs.filter((d) => !d.isVirtual), audio.monitorDevice, "System default output")} onChange={(v) => void save((d) => void (d.audio.monitorDevice = v || null))} />
      <EngineSummary engine={engine} />
    </Section>
  );
}

function MicSection() {
  const audio = useApp((s) => s.state?.settings.audio);
  const { save, later } = useSettingsSaver();
  if (!audio) return null;
  return (
    <Section title="Microphone & gate">
      <Toggle label="Noise suppression" checked={audio.noiseSuppression} onChange={(v) => void save((d) => void (d.audio.noiseSuppression = v))} hint="Removes keyboard and fan noise before the voice FX." />
      <Slider label="Mic gain" min={-24} max={24} step={0.5} value={audio.micGainDb} format={(v) => formatDb(v)} onChange={(v) => later("micGainDb", (d) => void (d.audio.micGainDb = v))} />
      <SelectField<GateMode> label="Mic gate" value={audio.gateMode} options={optionsOf(GATE_MODE_LABELS)} onChange={(v) => void save((d) => void (d.audio.gateMode = v))} hint={audio.gateMode === "sounderPtt" ? "Set the push-to-talk key under Hotkeys → Global shortcuts." : undefined} />
      {audio.gateMode === "voiceActivity" && (
        <Slider label="Voice activity threshold" min={-80} max={-10} step={1} value={audio.vadThresholdDb} format={(v) => `${v} dBFS`} onChange={(v) => later("vadThresholdDb", (d) => void (d.audio.vadThresholdDb = v))} />
      )}
      <Slider label="Gate release" min={0} max={1000} step={10} value={audio.gateReleaseMs} format={(v) => `${v} ms`} onChange={(v) => later("gateReleaseMs", (d) => void (d.audio.gateReleaseMs = v))} hint="Keeps the mic open briefly after you release PTT or stop talking." />
    </Section>
  );
}

function MixSection() {
  const audio = useApp((s) => s.state?.settings.audio);
  const { save, later } = useSettingsSaver();
  const soundboard = useDebouncedCallback((db: number) => void setVolume("soundboard", db), 60);
  const voice = useDebouncedCallback((db: number) => void setVolume("voice", db), 60);
  const monitor = useDebouncedCallback((db: number) => void setVolume("monitor", db), 60);
  if (!audio) return null;
  return (
    <Section title="Mix">
      <Slider label="Soundboard volume" min={-60} max={12} step={0.5} value={audio.soundboardVolumeDb} format={(v) => formatDb(v)} onChange={soundboard} />
      <Slider label="Voice volume" min={-60} max={12} step={0.5} value={audio.voiceVolumeDb} format={(v) => formatDb(v)} onChange={voice} />
      <Slider label="Monitor volume" min={-60} max={12} step={0.5} value={audio.monitorVolumeDb} format={(v) => formatDb(v)} onChange={monitor} />
      <Toggle label="Hear clips in my headphones" checked={audio.monitorClips} onChange={(v) => void save((d) => void (d.audio.monitorClips = v))} />
      <Toggle label="Hear myself" checked={audio.monitorVoice} onChange={(v) => void save((d) => void (d.audio.monitorVoice = v))} hint="Your processed voice in the headphones — use headphones to avoid echo." />
      <Toggle label="Duck my voice while clips play" checked={audio.duckingEnabled} onChange={(v) => void save((d) => void (d.audio.duckingEnabled = v))} />
      {audio.duckingEnabled && <Slider label="Ducking amount" min={0} max={24} step={1} value={audio.duckingDb} format={(v) => `−${v} dB`} onChange={(v) => later("duckingDb", (d) => void (d.audio.duckingDb = v))} />}
    </Section>
  );
}

function SafetySection() {
  const audio = useApp((s) => s.state?.settings.audio);
  const playback = useApp((s) => s.state?.settings.playback);
  const { save, later } = useSettingsSaver();
  if (!audio || !playback) return null;
  const guard = playback.spamGuard;
  return (
    <Section title="Safety & limits" description="Protects your teammates' ears and keeps you from getting muted.">
      <Slider label="Limiter ceiling" min={-12} max={0} step={0.1} value={audio.limiterCeilingDb} format={(v) => `${v.toFixed(1)} dBTP`} onChange={(v) => later("limiterCeilingDb", (d) => void (d.audio.limiterCeilingDb = Math.round(v * 10) / 10))} hint="The limiter is always on." />
      <Toggle label="Allow loud clips" checked={audio.allowLoudClips} onChange={(v) => void save((d) => void (d.audio.allowLoudClips = v))} hint="Raises the ceiling to −0.1 dBTP for intentionally loud memes. The limiter still runs." />
      <Slider label="Max clips at once" min={1} max={16} step={1} value={playback.maxPolyphony} onChange={(v) => later("maxPolyphony", (d) => void (d.playback.maxPolyphony = v))} />
      <Toggle label="Spam guard" checked={guard.enabled} onChange={(v) => void save((d) => void (d.playback.spamGuard.enabled = v))} hint="Rate-limits clip starts. Stop and Panic are never limited." />
      {guard.enabled && (
        <>
          <Slider label="Minimum gap between clips" min={0} max={10000} step={250} value={guard.minIntervalMs} format={(v) => `${(v / 1000).toFixed(2)} s`} onChange={(v) => later("minIntervalMs", (d) => void (d.playback.spamGuard.minIntervalMs = v))} />
          <Slider label="Max clips per minute" min={1} max={120} step={1} value={guard.maxPerMinute} onChange={(v) => later("maxPerMinute", (d) => void (d.playback.spamGuard.maxPerMinute = v))} />
        </>
      )}
    </Section>
  );
}

function AdvancedSection() {
  const bufferMs = useApp((s) => s.state?.settings.audio.bufferMs);
  const { later } = useSettingsSaver();
  if (bufferMs === undefined) return null;
  return (
    <Section title="Advanced">
      <Slider label="Audio buffer" min={2} max={50} step={1} value={bufferMs} format={(v) => `${v} ms`} onChange={(v) => later("bufferMs", (d) => void (d.audio.bufferMs = v))} hint="Lower = less delay. Raise it if you hear crackles (dropouts)." />
    </Section>
  );
}

/** Settings → Audio: devices, mic processing, mix, safety and engine. */
export function AudioPanel() {
  return (
    <>
      <DevicesSection />
      <MicSection />
      <MixSection />
      <SafetySection />
      <AdvancedSection />
    </>
  );
}
