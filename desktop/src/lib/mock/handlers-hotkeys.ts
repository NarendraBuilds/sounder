/** Mock handlers: hotkeys/macros CRUD, OS registration refusal and conflict detection (PRD FR-5.4). */
import type { GlobalHotkeySettings, Hotkey, HotkeyConflict } from "../../bindings";
import { formatAccelerator, isBareKey, normalizeAccelerator, parseAccelerator, sameAccelerator, triggerAccelerators } from "../accelerator";
import { stepError } from "../macro";
import type { MockState } from "./state";
import type { HandlerGroup } from "./types";

type HotkeyCommands = "list_hotkeys" | "save_hotkey" | "delete_hotkey" | "check_hotkey_conflicts" | "set_hotkeys_suspended";

/** Shortcuts Windows reserves; registering them fails. */
const OS_REFUSED = ["PrintScreen", "Super+L"];

/** Shortcuts the OS or common apps already use (registering works but steals them). */
const SYSTEM_SHORTCUTS: [string, string][] = [
  ["Alt+Tab", "Windows: switch apps"],
  ["Alt+F4", "Windows: close window"],
  ["Alt+Escape", "Windows: cycle windows"],
  ["CommandOrControl+Escape", "Windows: Start menu"],
  ["CommandOrControl+Shift+Escape", "Windows: Task Manager"],
  ["CommandOrControl+Alt+Delete", "Windows: security screen"],
  ["CommandOrControl+Shift+M", "Discord: toggle mute"],
  ["CommandOrControl+Shift+D", "Discord: toggle deafen"],
  ["Alt+Z", "NVIDIA overlay"],
  ["Alt+F9", "NVIDIA ShadowPlay record"],
];

const GLOBAL_LABELS: Record<keyof GlobalHotkeySettings, string> = {
  pushToTalk: "Push-to-talk",
  panic: "Panic",
  toggleFx: "Toggle voice FX",
  stopAll: "Stop all clips",
  toggleMicMute: "Mute mic",
  abCompare: "A/B compare",
  autoPressGamePtt: "Game PTT auto-press",
};

function sameKey(a: string, b: string): boolean {
  return sameAccelerator(a, b) || a.trim().toLowerCase() === b.trim().toLowerCase();
}

function isOsRefused(acc: string): boolean {
  return OS_REFUSED.some((r) => sameAccelerator(acc, r));
}

function hotkeyLabel(h: Hotkey, s: MockState): string {
  if (h.name.trim()) return h.name;
  const step = h.steps[0];
  if (step?.type === "playClip") return s.clips.find((c) => c.id === step.clipId)?.name ?? "a clip";
  return "another hotkey";
}

/** Do two profile scopes overlap (`null` = every profile)? */
function scopesOverlap(a: string | null, b: string | null): boolean {
  return a === null || b === null || a === b;
}

/** All conflicts for a (possibly unsaved) hotkey. */
export function findConflicts(s: MockState, hotkey: Hotkey): HotkeyConflict[] {
  const out: HotkeyConflict[] = [];
  const seen = new Set<string>();
  const push = (c: HotkeyConflict) => {
    const key = `${c.kind}|${c.message}`;
    if (!seen.has(key)) {
      seen.add(key);
      out.push(c);
    }
  };
  const accs = triggerAccelerators(hotkey.trigger).filter((a) => a.trim() !== "");
  for (const acc of accs) {
    const label = formatAccelerator(acc);
    if (!parseAccelerator(acc)) {
      push({ kind: "unavailable", message: `"${acc}" isn't a valid shortcut`, hotkeyId: null });
      continue;
    }
    if (isOsRefused(acc)) push({ kind: "unavailable", message: `${label} is reserved by Windows and can't be registered`, hotkeyId: null });

    for (const other of s.hotkeys) {
      if (other.id === hotkey.id || !other.enabled || !scopesOverlap(other.profileId, hotkey.profileId)) continue;
      if (triggerAccelerators(other.trigger).some((o) => o && sameKey(o, acc))) {
        push({ kind: "sounder", message: `${label} is already used by "${hotkeyLabel(other, s)}"`, hotkeyId: other.id });
      }
    }
    for (const [key, name] of Object.entries(GLOBAL_LABELS) as [keyof GlobalHotkeySettings, string][]) {
      const bound = s.settings.hotkeys[key];
      if (bound && sameKey(bound, acc)) push({ kind: "sounder", message: `${label} is the global ${name} hotkey`, hotkeyId: null });
    }

    const profiles = hotkey.profileId === null ? s.profiles : s.profiles.filter((p) => p.id === hotkey.profileId);
    for (const p of profiles) {
      for (const b of p.gameBinds) {
        if (sameKey(b.accelerator, acc)) push({ kind: "gameBind", message: `Bound to '${b.action}' in ${p.name} by default`, hotkeyId: null });
      }
    }

    const norm = normalizeAccelerator(acc);
    const parsed = parseAccelerator(acc)!;
    for (const [sys, what] of SYSTEM_SHORTCUTS) {
      if (sameAccelerator(sys, acc)) push({ kind: "system", message: `${label} is used by ${what}`, hotkeyId: null });
    }
    if (parsed.modifiers.includes("Super") && norm !== null) {
      push({ kind: "system", message: `Windows-key shortcuts like ${label} are usually taken by Windows`, hotkeyId: null });
    }

    if (isBareKey(acc)) {
      push({ kind: "bareKey", message: `${label} has no modifier, so it also types into game chat and fires while typing`, hotkeyId: null });
    }
  }
  return out;
}

function validateHotkey(s: MockState, hotkey: Hotkey): void {
  const accs = triggerAccelerators(hotkey.trigger);
  if (accs.some((a) => !a.trim())) throw new Error("Record a key for the trigger first");
  for (const acc of accs) {
    if (!parseAccelerator(acc)) throw new Error(`"${acc}" isn't a valid shortcut`);
    if (isOsRefused(acc)) throw new Error(`Windows refused to register ${formatAccelerator(acc)}`);
  }
  if (hotkey.trigger.type === "chord" && sameAccelerator(hotkey.trigger.leader, hotkey.trigger.key)) {
    throw new Error("A chord needs two different keys");
  }
  if (hotkey.trigger.type === "doubleTap" && (hotkey.trigger.windowMs < 100 || hotkey.trigger.windowMs > 1000)) {
    throw new Error("Double-tap window must be 100–1000 ms");
  }
  if (hotkey.trigger.type === "chord" && (hotkey.trigger.timeoutMs < 200 || hotkey.trigger.timeoutMs > 5000)) {
    throw new Error("Chord timeout must be 200–5000 ms");
  }
  if (hotkey.steps.length === 0) throw new Error("Add at least one action");
  if (hotkey.steps.length > 32) throw new Error("A macro can have at most 32 steps");
  for (const step of hotkey.steps) {
    const err = stepError(step);
    if (err) throw new Error(err);
    if ((step.type === "playClip" || step.type === "stopClip") && !s.clips.some((c) => c.id === step.clipId)) throw new Error("A step refers to a deleted clip");
    if (step.type === "playRandom" && !s.collections.some((c) => c.id === step.collectionId)) throw new Error("A step refers to a deleted collection");
    if (step.type === "setPreset" && !s.presets.some((p) => p.id === step.presetId)) throw new Error("A step refers to a deleted preset");
  }
  if (hotkey.profileId !== null && !s.profiles.some((p) => p.id === hotkey.profileId)) throw new Error("Unknown profile");
}

/** Hotkey CRUD, conflict detection and suspension handlers. */
export function hotkeyHandlers(s: MockState): HandlerGroup<HotkeyCommands> {
  return {
    list_hotkeys: () => structuredClone(s.hotkeys),

    save_hotkey: async ({ hotkey }) => {
      validateHotkey(s, hotkey);
      await s.sleep(60);
      const first = hotkey.steps[0];
      const fallbackName = first?.type === "playClip" ? (s.clips.find((c) => c.id === first.clipId)?.name ?? "Hotkey") : "Macro";
      const exists = s.hotkeys.some((h) => h.id === hotkey.id);
      const saved: Hotkey = { ...structuredClone(hotkey), name: hotkey.name.trim() || fallbackName, id: exists ? hotkey.id : s.newId("hk") };
      if (exists) s.hotkeys = s.hotkeys.map((h) => (h.id === saved.id ? saved : h));
      else s.hotkeys.push(saved);
      s.bumpLibrary();
      return structuredClone(saved);
    },

    delete_hotkey: ({ hotkeyId }) => {
      if (!s.hotkeys.some((h) => h.id === hotkeyId)) throw new Error(`Hotkey not found: ${hotkeyId}`);
      s.hotkeys = s.hotkeys.filter((h) => h.id !== hotkeyId);
      s.bumpLibrary();
      return null;
    },

    check_hotkey_conflicts: ({ hotkey }) => findConflicts(s, hotkey),

    set_hotkeys_suspended: ({ suspended }) => {
      s.hotkeysSuspended = suspended;
      return null;
    },
  };
}
