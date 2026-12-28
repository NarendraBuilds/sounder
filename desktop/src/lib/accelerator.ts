/**
 * Keyboard/mouse input -> Tauri global-shortcut accelerator strings (pure, no DOM access).
 *
 * Syntax (tauri-plugin-global-shortcut / `global-hotkey` crate): `Modifier+Modifier+Key`, e.g.
 * `"CommandOrControl+Alt+1"`, `"Shift+F13"`, `"Numpad1"`. Mouse side buttons are handled by the
 * desktop app's mouse hook and spelled `"Mouse4"` / `"Mouse5"`.
 */
import type { Trigger } from "../bindings";

/** Canonical modifier tokens in display/serialization order. */
export const MODIFIER_ORDER = ["CommandOrControl", "Alt", "Shift", "Super"] as const;
/** Accelerator modifier, in canonical order. */
export type Modifier = (typeof MODIFIER_ORDER)[number];

/** The subset of `KeyboardEvent` the mapping needs (lets tests pass plain objects). */
export interface KeyLike {
  code: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
}

/** Physical key codes that are modifiers; pressing one alone never completes a shortcut. */
const MODIFIER_CODES = new Set([
  "ShiftLeft",
  "ShiftRight",
  "ControlLeft",
  "ControlRight",
  "AltLeft",
  "AltRight",
  "MetaLeft",
  "MetaRight",
  "OSLeft",
  "OSRight",
  "Fn",
  "FnLock",
]);

const NAMED_CODES = new Set([
  "Space",
  "Enter",
  "Tab",
  "Backspace",
  "Escape",
  "CapsLock",
  "Delete",
  "Insert",
  "Home",
  "End",
  "PageUp",
  "PageDown",
  "PrintScreen",
  "ScrollLock",
  "Pause",
  "NumLock",
  "ArrowUp",
  "ArrowDown",
  "ArrowLeft",
  "ArrowRight",
  "Backquote",
  "Minus",
  "Equal",
  "BracketLeft",
  "BracketRight",
  "Backslash",
  "Semicolon",
  "Quote",
  "Comma",
  "Period",
  "Slash",
  "NumpadAdd",
  "NumpadSubtract",
  "NumpadMultiply",
  "NumpadDivide",
  "NumpadDecimal",
  "NumpadEnter",
  "NumpadEqual",
  "AudioVolumeMute",
  "AudioVolumeUp",
  "AudioVolumeDown",
  "MediaPlayPause",
  "MediaPlay",
  "MediaPause",
  "MediaStop",
  "MediaTrackNext",
  "MediaTrackPrevious",
]);

/** Alias (upper-case) -> canonical key token, mirroring the `global-hotkey` parser. */
const KEY_ALIASES: Record<string, string> = {
  "`": "Backquote",
  "\\": "Backslash",
  "[": "BracketLeft",
  "]": "BracketRight",
  ",": "Comma",
  "=": "Equal",
  "-": "Minus",
  ".": "Period",
  "'": "Quote",
  ";": "Semicolon",
  "/": "Slash",
  PAUSEBREAK: "Pause",
  ESC: "Escape",
  UP: "ArrowUp",
  DOWN: "ArrowDown",
  LEFT: "ArrowLeft",
  RIGHT: "ArrowRight",
  NUMADD: "NumpadAdd",
  NUMPADPLUS: "NumpadAdd",
  NUMPLUS: "NumpadAdd",
  NUMDECIMAL: "NumpadDecimal",
  NUMDIVIDE: "NumpadDivide",
  NUMENTER: "NumpadEnter",
  NUMEQUAL: "NumpadEqual",
  NUMMULTIPLY: "NumpadMultiply",
  NUMSUBTRACT: "NumpadSubtract",
  VOLUMEDOWN: "AudioVolumeDown",
  VOLUMEUP: "AudioVolumeUp",
  VOLUMEMUTE: "AudioVolumeMute",
  MEDIATRACKPREV: "MediaTrackPrevious",
  XBUTTON1: "Mouse4",
  XBUTTON2: "Mouse5",
};

const MODIFIER_ALIASES: Record<string, Modifier> = {
  COMMANDORCONTROL: "CommandOrControl",
  COMMANDORCTRL: "CommandOrControl",
  CMDORCTRL: "CommandOrControl",
  CMDORCONTROL: "CommandOrControl",
  CONTROL: "CommandOrControl",
  CTRL: "CommandOrControl",
  ALT: "Alt",
  OPTION: "Alt",
  SHIFT: "Shift",
  SUPER: "Super",
  COMMAND: "Super",
  CMD: "Super",
  META: "Super",
  WIN: "Super",
};

const CANONICAL_BY_UPPER: Map<string, string> = (() => {
  const m = new Map<string, string>();
  for (const name of NAMED_CODES) m.set(name.toUpperCase(), name);
  for (let c = 65; c <= 90; c++) {
    const ch = String.fromCharCode(c);
    m.set(ch, ch);
    m.set(`KEY${ch}`, ch);
  }
  for (let d = 0; d <= 9; d++) {
    m.set(String(d), String(d));
    m.set(`DIGIT${d}`, String(d));
    m.set(`NUMPAD${d}`, `Numpad${d}`);
    m.set(`NUM${d}`, `Numpad${d}`);
  }
  for (let f = 1; f <= 24; f++) m.set(`F${f}`, `F${f}`);
  m.set("MOUSE4", "Mouse4");
  m.set("MOUSE5", "Mouse5");
  for (const [alias, canonical] of Object.entries(KEY_ALIASES)) m.set(alias, canonical);
  return m;
})();

/** Is this physical key a modifier (Shift/Ctrl/Alt/Win)? */
export function isModifierCode(code: string): boolean {
  return MODIFIER_CODES.has(code);
}

/**
 * Map a `KeyboardEvent.code` to the accelerator key token, or `null` when the key can't be bound
 * (modifiers on their own, IME/locale-specific keys).
 */
export function codeToAcceleratorKey(code: string): string | null {
  if (!code || MODIFIER_CODES.has(code)) return null;
  const m = /^Key([A-Z])$/.exec(code);
  if (m) return m[1]!;
  const d = /^Digit([0-9])$/.exec(code);
  if (d) return d[1]!;
  if (/^Numpad[0-9]$/.test(code)) return code;
  const f = /^F([0-9]{1,2})$/.exec(code);
  if (f) {
    const n = Number(f[1]);
    return n >= 1 && n <= 24 ? code : null;
  }
  return NAMED_CODES.has(code) ? code : null;
}

/** Modifiers currently held in an event, in canonical order. */
export function eventModifiers(e: Pick<KeyLike, "ctrlKey" | "altKey" | "shiftKey" | "metaKey">): Modifier[] {
  const mods: Modifier[] = [];
  if (e.ctrlKey) mods.push("CommandOrControl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (e.metaKey) mods.push("Super");
  return mods;
}

/** Join modifiers and key into an accelerator string (modifiers sorted canonically). */
export function buildAccelerator(mods: Iterable<Modifier>, key: string): string {
  const set = new Set(mods);
  const ordered = MODIFIER_ORDER.filter((m) => set.has(m));
  return [...ordered, key].join("+");
}

/**
 * Accelerator for a key press, or `null` if only modifiers are held so far (keep recording).
 * The physical `code` is used (layout independent, NumLock independent for the numpad).
 */
export function keyEventToAccelerator(e: KeyLike): string | null {
  const key = codeToAcceleratorKey(e.code);
  if (!key) return null;
  return buildAccelerator(eventModifiers(e), key);
}

/**
 * Accelerator for a mouse button (`MouseEvent.button`): 3 = back/XButton1 -> `"Mouse4"`,
 * 4 = forward/XButton2 -> `"Mouse5"`. Other buttons are not bindable.
 */
export function mouseButtonToAccelerator(button: number): string | null {
  if (button === 3) return "Mouse4";
  if (button === 4) return "Mouse5";
  return null;
}

/** Parsed accelerator. */
export interface ParsedAccelerator {
  modifiers: Modifier[];
  key: string;
}

/**
 * Parse an accelerator string (accepting the same aliases as the Rust parser). Returns `null`
 * for malformed input: empty tokens, unknown keys, more than one main key, or modifiers only.
 */
export function parseAccelerator(accelerator: string): ParsedAccelerator | null {
  const raw = accelerator.trim();
  if (!raw) return null;
  // A literal "+" key isn't supported by the Rust parser either.
  const tokens = raw.split("+").map((t) => t.trim());
  if (tokens.some((t) => t === "")) return null;
  const mods = new Set<Modifier>();
  let key: string | null = null;
  for (const token of tokens) {
    const upper = token.toUpperCase();
    if (key !== null) return null; // key must come last, only one key
    const mod = tokens.length > 1 ? MODIFIER_ALIASES[upper] : undefined;
    if (mod) {
      mods.add(mod);
      continue;
    }
    const canonical = CANONICAL_BY_UPPER.get(upper);
    if (!canonical) return null;
    key = canonical;
  }
  if (key === null) return null;
  return { modifiers: MODIFIER_ORDER.filter((m) => mods.has(m)), key };
}

/** True when the string parses as an accelerator. */
export function isValidAccelerator(accelerator: string): boolean {
  return parseAccelerator(accelerator) !== null;
}

/** Canonical spelling used for equality checks (`"ctrl+alt+num1"` -> `"CommandOrControl+Alt+Numpad1"`). */
export function normalizeAccelerator(accelerator: string): string | null {
  const p = parseAccelerator(accelerator);
  return p ? buildAccelerator(p.modifiers, p.key) : null;
}

/** Do two accelerators denote the same shortcut? */
export function sameAccelerator(a: string, b: string): boolean {
  const na = normalizeAccelerator(a);
  return na !== null && na === normalizeAccelerator(b);
}

const PRINTABLE_NAMED = new Set([
  "Space",
  "Backquote",
  "Minus",
  "Equal",
  "BracketLeft",
  "BracketRight",
  "Backslash",
  "Semicolon",
  "Quote",
  "Comma",
  "Period",
  "Slash",
  "NumpadAdd",
  "NumpadSubtract",
  "NumpadMultiply",
  "NumpadDivide",
  "NumpadDecimal",
]);

/** A key without modifiers that also types text into the game/chat (letters, digits, punctuation). */
export function isBareKey(accelerator: string): boolean {
  const p = parseAccelerator(accelerator);
  if (!p || p.modifiers.length > 0) return false;
  return /^[A-Z0-9]$/.test(p.key) || /^Numpad[0-9]$/.test(p.key) || PRINTABLE_NAMED.has(p.key);
}

const KEY_LABELS: Record<string, string> = {
  Backquote: "`",
  Minus: "-",
  Equal: "=",
  BracketLeft: "[",
  BracketRight: "]",
  Backslash: "\\",
  Semicolon: ";",
  Quote: "'",
  Comma: ",",
  Period: ".",
  Slash: "/",
  ArrowUp: "↑",
  ArrowDown: "↓",
  ArrowLeft: "←",
  ArrowRight: "→",
  Escape: "Esc",
  Delete: "Del",
  Insert: "Ins",
  PageUp: "PgUp",
  PageDown: "PgDn",
  PrintScreen: "PrtSc",
  ScrollLock: "ScrLk",
  CapsLock: "Caps Lock",
  Backspace: "Backspace",
  NumpadAdd: "Num +",
  NumpadSubtract: "Num -",
  NumpadMultiply: "Num *",
  NumpadDivide: "Num /",
  NumpadDecimal: "Num .",
  NumpadEnter: "Num Enter",
  NumpadEqual: "Num =",
  NumLock: "Num Lock",
  Mouse4: "Mouse 4",
  Mouse5: "Mouse 5",
  AudioVolumeMute: "Mute",
  AudioVolumeUp: "Vol +",
  AudioVolumeDown: "Vol -",
  MediaPlayPause: "Play/Pause",
  MediaTrackNext: "Next track",
  MediaTrackPrevious: "Prev track",
};

const MOD_LABELS: Record<Modifier, string> = {
  CommandOrControl: "Ctrl",
  Alt: "Alt",
  Shift: "Shift",
  Super: "Win",
};

/** Human label of a key token (`"Numpad1"` -> `"Num 1"`). */
export function keyLabel(key: string): string {
  if (KEY_LABELS[key]) return KEY_LABELS[key]!;
  const n = /^Numpad([0-9])$/.exec(key);
  if (n) return `Num ${n[1]}`;
  return key;
}

/** Display label for an accelerator (`"CommandOrControl+Alt+1"` -> `"Ctrl+Alt+1"`). Unparseable input is returned as-is. */
export function formatAccelerator(accelerator: string | null | undefined): string {
  if (!accelerator) return "";
  const p = parseAccelerator(accelerator);
  if (!p) return accelerator;
  return [...p.modifiers.map((m) => MOD_LABELS[m]), keyLabel(p.key)].join("+");
}

/** Display label for a full trigger (`"2× F5"`, `"F13 → 1"`). */
export function formatTrigger(trigger: Trigger): string {
  switch (trigger.type) {
    case "shortcut":
      return formatAccelerator(trigger.accelerator);
    case "doubleTap":
      return `2× ${formatAccelerator(trigger.accelerator)}`;
    case "chord":
      return `${formatAccelerator(trigger.leader)} → ${formatAccelerator(trigger.key)}`;
  }
}

/** All accelerators a trigger listens to (for conflict checks and validation). */
export function triggerAccelerators(trigger: Trigger): string[] {
  switch (trigger.type) {
    case "shortcut":
    case "doubleTap":
      return [trigger.accelerator];
    case "chord":
      return [trigger.leader, trigger.key];
  }
}
