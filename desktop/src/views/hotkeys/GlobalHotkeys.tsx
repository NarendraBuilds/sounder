/**
 * App-wide shortcuts (`settings.hotkeys`): push-to-talk, panic, toggle FX, stop all, mute, A/B,
 * and the opt-in auto-press of the game's PTT (with a fair-play warning).
 */
import { useState } from "react";
import type { GlobalHotkeySettings, HotkeyConflict } from "../../bindings";
import { Icon } from "../../components/Icon";
import { Section } from "../../components/controls";
import { api } from "../../lib/api";
import { useApp } from "../../store/app";
import { confirmDialog } from "../../store/dialogs";
import { run } from "../../store/run";
import { KeyRecorder } from "./KeyRecorder";

/** Rows in display order. */
export const GLOBAL_HOTKEYS: { key: keyof GlobalHotkeySettings; label: string; hint: string }[] = [
  { key: "pushToTalk", label: "Push-to-talk", hint: "Hold to open your mic (when the gate mode is Push-to-talk)." },
  { key: "panic", label: "Panic", hint: "Stops all clips, bypasses voice FX and silences clips until you play another one. Always wins." },
  { key: "toggleFx", label: "Toggle voice FX", hint: "Voice changer on/off." },
  { key: "stopAll", label: "Stop all clips", hint: "Silence the soundboard." },
  { key: "toggleMicMute", label: "Mute / unmute mic", hint: "Your voice only — clips still play." },
  { key: "abCompare", label: "A/B compare (hold)", hint: "Hold to hear your dry voice." },
  { key: "autoPressGamePtt", label: "Game PTT key to auto-press", hint: "Sounder holds this key while clips play so teammates hear them." },
];

const FAIR_PLAY =
  "Auto-pressing your game's push-to-talk key simulates input. Some games and leagues treat automated input as a violation, and it's always disabled in competitive profiles (e.g. VALORANT). Only use it where it's allowed.";

/** A synthetic hotkey used to ask the core about conflicts for a global shortcut. */
function probe(accelerator: string) {
  return { id: "", name: "", enabled: true, profileId: null, trigger: { type: "shortcut" as const, accelerator }, steps: [{ type: "stopAll" as const }] };
}

/** Global hotkeys (push-to-talk, panic, toggle FX…) with conflict warnings. */
export function GlobalHotkeys() {
  const hotkeys = useApp((s) => s.state?.settings.hotkeys);
  const update = useApp((s) => s.updateSettings);
  const [conflicts, setConflicts] = useState<Partial<Record<keyof GlobalHotkeySettings, HotkeyConflict[]>>>({});
  if (!hotkeys) return null;

  const set = async (key: keyof GlobalHotkeySettings, accelerator: string) => {
    if (key === "autoPressGamePtt" && accelerator && !hotkeys.autoPressGamePtt) {
      const ok = await confirmDialog({ title: "Enable auto-press of the game PTT?", message: FAIR_PLAY, confirmLabel: "I understand, enable" });
      if (!ok) return;
    }
    const value = accelerator || null;
    // Check before saving so the shortcut doesn't conflict with its own (new) binding.
    // The game PTT key is *meant* to match a game bind, so it isn't checked.
    const found = value && value !== hotkeys[key] && key !== "autoPressGamePtt" ? await run(api.checkHotkeyConflicts(probe(value)), { silent: true }) : [];
    const saved = await update((d) => void (d.hotkeys[key] = value));
    setConflicts((c) => ({ ...c, [key]: saved ? (found ?? []) : [] }));
  };

  return (
    <Section title="Global shortcuts" description="Work everywhere, even while a game has focus.">
      <ul className="global-hotkeys">
        {GLOBAL_HOTKEYS.map((row) => (
          <li key={row.key} className="global-row">
            <div className="global-label">
              <span>{row.label}</span>
              <span className="hint">{row.hint}</span>
            </div>
            <KeyRecorder label={row.label} value={hotkeys[row.key] ?? ""} onChange={(acc) => void set(row.key, acc)} />
            {row.key === "autoPressGamePtt" && (
              <p className="warn-note" role="note">
                <Icon name="alert" size={14} /> {FAIR_PLAY}
              </p>
            )}
            {(conflicts[row.key] ?? []).map((c, i) => (
              <p key={i} className="conflict warn">
                <Icon name="alert" size={14} /> {c.message}
              </p>
            ))}
          </li>
        ))}
      </ul>
    </Section>
  );
}
