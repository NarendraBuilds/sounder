import { describe, expect, test } from "bun:test";
import {
  codeToAcceleratorKey,
  formatAccelerator,
  formatTrigger,
  isBareKey,
  isValidAccelerator,
  keyEventToAccelerator,
  mouseButtonToAccelerator,
  normalizeAccelerator,
  sameAccelerator,
  triggerAccelerators,
  type KeyLike,
} from "../src/lib/accelerator";
import { recorderAction } from "../src/views/hotkeys/KeyRecorder";

function key(code: string, mods: Partial<Omit<KeyLike, "code">> = {}): KeyLike {
  return { code, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...mods };
}

describe("KeyboardEvent.code -> accelerator", () => {
  test("letters, digits, numpad, function keys and named keys", () => {
    expect(codeToAcceleratorKey("KeyA")).toBe("A");
    expect(codeToAcceleratorKey("Digit7")).toBe("7");
    expect(codeToAcceleratorKey("Numpad3")).toBe("Numpad3");
    expect(codeToAcceleratorKey("F13")).toBe("F13");
    expect(codeToAcceleratorKey("F24")).toBe("F24");
    expect(codeToAcceleratorKey("F25")).toBeNull();
    expect(codeToAcceleratorKey("Space")).toBe("Space");
    expect(codeToAcceleratorKey("ArrowLeft")).toBe("ArrowLeft");
  });

  test("modifiers alone and unknown codes are not bindable", () => {
    for (const code of ["ShiftLeft", "ControlRight", "AltLeft", "MetaLeft", "", "IntlRo-ish"]) expect(codeToAcceleratorKey(code)).toBeNull();
  });

  test("modifiers are emitted in canonical order, independent of layout", () => {
    expect(keyEventToAccelerator(key("KeyK", { shiftKey: true, ctrlKey: true }))).toBe("CommandOrControl+Shift+K");
    expect(keyEventToAccelerator(key("Numpad1", { altKey: true, ctrlKey: true }))).toBe("CommandOrControl+Alt+Numpad1");
    expect(keyEventToAccelerator(key("F5", { metaKey: true }))).toBe("Super+F5");
    expect(keyEventToAccelerator(key("ShiftLeft", { shiftKey: true }))).toBeNull();
  });

  test("mouse side buttons 3/4 map to Mouse4/Mouse5; others are not bindable", () => {
    expect(mouseButtonToAccelerator(3)).toBe("Mouse4");
    expect(mouseButtonToAccelerator(4)).toBe("Mouse5");
    for (const b of [0, 1, 2, 5]) expect(mouseButtonToAccelerator(b)).toBeNull();
  });
});

describe("accelerator parsing and display", () => {
  test("aliases normalize to the canonical spelling", () => {
    expect(normalizeAccelerator("ctrl+alt+num1")).toBe("CommandOrControl+Alt+Numpad1");
    expect(sameAccelerator("Shift+Ctrl+F", "CommandOrControl+Shift+F")).toBe(true);
    expect(sameAccelerator("Ctrl+F", "Ctrl+G")).toBe(false);
  });

  test("malformed accelerators are rejected", () => {
    for (const bad of ["", "Ctrl+", "Ctrl", "A+B", "Ctrl++A", "NotAKey"]) expect(isValidAccelerator(bad)).toBe(false);
    expect(isValidAccelerator("Mouse4")).toBe(true);
  });

  test("human labels", () => {
    expect(formatAccelerator("CommandOrControl+Alt+Numpad1")).toBe("Ctrl+Alt+Num 1");
    expect(formatAccelerator("Mouse5")).toBe("Mouse 5");
    expect(formatAccelerator(null)).toBe("");
    expect(formatTrigger({ type: "doubleTap", accelerator: "F5", windowMs: 300 })).toBe("2× F5");
    expect(formatTrigger({ type: "chord", leader: "F13", key: "1", timeoutMs: 1500 })).toBe("F13 → 1");
    expect(triggerAccelerators({ type: "chord", leader: "F13", key: "1", timeoutMs: 1500 })).toEqual(["F13", "1"]);
  });

  test("bare typing keys are flagged (they would fire while chatting)", () => {
    expect(isBareKey("K")).toBe(true);
    expect(isBareKey("Numpad4")).toBe(true);
    expect(isBareKey("F13")).toBe(false);
    expect(isBareKey("Ctrl+K")).toBe(false);
  });
});

describe("key recorder actions", () => {
  test("Escape cancels, Backspace/Delete clear, modifiers keep recording with a preview", () => {
    expect(recorderAction(key("Escape"))).toEqual({ kind: "cancel" });
    expect(recorderAction(key("Backspace"))).toEqual({ kind: "clear" });
    expect(recorderAction(key("Delete"))).toEqual({ kind: "clear" });
    expect(recorderAction(key("ControlLeft", { ctrlKey: true }))).toEqual({ kind: "pending", preview: "Ctrl+…" });
    expect(recorderAction(key("ShiftLeft", { ctrlKey: true, shiftKey: true }))).toEqual({ kind: "pending", preview: "Ctrl+Shift+…" });
  });

  test("a non-modifier key completes the accelerator (modified Escape is bindable)", () => {
    expect(recorderAction(key("KeyQ", { altKey: true }))).toEqual({ kind: "set", accelerator: "Alt+Q" });
    expect(recorderAction(key("Escape", { shiftKey: true }))).toEqual({ kind: "set", accelerator: "Shift+Escape" });
    expect(recorderAction(key("Lang1"))).toEqual({ kind: "pending", preview: "…" });
  });
});
