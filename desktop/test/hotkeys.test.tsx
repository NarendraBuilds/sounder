import { afterEach, describe, expect, test } from "bun:test";
import { fireEvent, screen, within } from "@testing-library/react";
import type { Hotkey } from "../src/bindings";
import { newHotkey } from "../src/lib/macro";
import { useLibrary } from "../src/store/library";
import { useUi } from "../src/store/ui";
import { CONFLICT_DEBOUNCE_MS, HotkeyEditor, hotkeyProblems } from "../src/views/hotkeys/HotkeyEditor";
import { HotkeysView } from "../src/views/hotkeys/HotkeysView";
import { actAsync, boot, renderUi, settle, shutdown } from "./helpers";

afterEach(shutdown);

function firstClipId(): string {
  const id = useLibrary.getState().page?.clips[0]?.id;
  if (!id) throw new Error("library page is empty");
  return id;
}

function saveButton(): HTMLButtonElement {
  return within(screen.getByRole("dialog")).getByRole("button", { name: "Save hotkey" }) as HTMLButtonElement;
}

/** Start the shortcut recorder and press a key (KeyboardEvent.code + modifiers). */
async function record(code: string, mods: { ctrlKey?: boolean; altKey?: boolean; shiftKey?: boolean } = {}) {
  const btn = screen.getByRole("button", { name: /^Shortcut:/ });
  await actAsync(() => fireEvent.click(btn));
  expect(btn.getAttribute("aria-label")).toMatch(/press a key combination/);
  await actAsync(() => fireEvent.keyDown(btn, { code, key: code, ...mods }));
}

function conflictTexts(): string[] {
  const list = screen.queryByRole("list", { name: "Conflicts" });
  return list ? Array.from(list.querySelectorAll("li")).map((li) => li.textContent ?? "") : [];
}

describe("hotkey editor", () => {
  test("blocks saving until a shortcut is recorded; recording suspends hotkeys", async () => {
    const h = await boot();
    await renderUi(<HotkeyEditor hotkey={newHotkey(firstClipId())} />);
    expect(screen.getByRole("dialog", { name: "New hotkey" })).toBeTruthy();
    expect(within(screen.getByRole("list", { name: "Before saving" })).getByText("Record a shortcut")).toBeTruthy();
    expect(saveButton().disabled).toBe(true);

    h.clearCalls();
    await record("KeyK", { ctrlKey: true, altKey: true });
    expect(h.calls("set_hotkeys_suspended")).toEqual([{ suspended: true }, { suspended: false }]);
    expect(screen.getByRole("button", { name: /^Shortcut:/ }).textContent).toContain("Ctrl+Alt+K");
    expect(screen.queryByRole("list", { name: "Before saving" }) === null).toBe(true);
    expect(saveButton().disabled).toBe(false);
  });

  test("debounced conflict check lists clashes with existing hotkeys and bare keys", async () => {
    const h = await boot();
    await renderUi(<HotkeyEditor hotkey={newHotkey(firstClipId())} />);
    h.clearCalls();
    await record("Numpad1");
    // Nothing is asked before the debounce elapses.
    expect(h.calls("check_hotkey_conflicts")).toEqual([]);
    await settle(CONFLICT_DEBOUNCE_MS + 60);

    const checks = h.calls("check_hotkey_conflicts");
    expect(checks.length).toBe(1);
    expect(checks[0]!.hotkey.trigger).toEqual({ type: "shortcut", accelerator: "Numpad1" });
    const texts = conflictTexts();
    expect(texts.some((t) => t.includes('already used by "Vine Boom"'))).toBe(true);
    expect(texts.some((t) => t.includes("has no modifier"))).toBe(true);
    // The clash links to the other hotkey's editor.
    expect(within(screen.getByRole("list", { name: "Conflicts" })).getByRole("button", { name: /Edit “Vine Boom”/ })).toBeTruthy();
    // Warnings don't block saving.
    expect(saveButton().disabled).toBe(false);
  });

  test("profile scope matters: Mouse5 only clashes inside the Valorant profile", async () => {
    await boot();
    await renderUi(<HotkeyEditor hotkey={{ ...newHotkey(firstClipId()), profileId: "pr_default" }} />);
    const btn = screen.getByRole("button", { name: /^Shortcut:/ });
    await actAsync(() => fireEvent.click(btn));
    await actAsync(() => fireEvent.mouseDown(btn, { button: 4 }));
    expect(btn.textContent).toContain("Mouse 5");
    await settle(CONFLICT_DEBOUNCE_MS + 60);
    expect(conflictTexts().some((t) => t.includes("Jett ult"))).toBe(false);

    fireEvent.change(screen.getByLabelText("Active in"), { target: { value: "pr_valorant" } });
    await settle(CONFLICT_DEBOUNCE_MS + 60);
    expect(conflictTexts().some((t) => t.includes('already used by "Jett ult"'))).toBe(true);
  });

  test("a shortcut Windows refuses blocks saving", async () => {
    await boot();
    await renderUi(<HotkeyEditor hotkey={newHotkey(firstClipId())} />);
    await record("PrintScreen");
    await settle(CONFLICT_DEBOUNCE_MS + 60);
    expect(conflictTexts().some((t) => t.includes("reserved by Windows"))).toBe(true);
    expect(saveButton().disabled).toBe(true);
  });

  test("saving sends save_hotkey, reloads the list and closes the editor", async () => {
    const h = await boot();
    const clipId = firstClipId();
    await actAsync(() => useUi.getState().editHotkey(newHotkey(clipId)));
    await renderUi(<HotkeyEditor hotkey={useUi.getState().hotkeyDraft!} />);
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "My new key" } });
    await record("F20", { ctrlKey: true });
    await settle(CONFLICT_DEBOUNCE_MS + 60);
    expect(conflictTexts()).toEqual([]);
    h.clearCalls();
    await actAsync(() => fireEvent.click(saveButton()));
    await settle(100);

    const saved = h.calls("save_hotkey");
    expect(saved.length).toBe(1);
    expect(saved[0]!.hotkey).toMatchObject({ id: "", name: "My new key", trigger: { type: "shortcut", accelerator: "CommandOrControl+F20" }, steps: [{ type: "playClip", clipId }] });
    expect(h.calls("list_hotkeys").length).toBeGreaterThan(0);
    expect(h.mock.state.hotkeys.some((x) => x.name === "My new key")).toBe(true);
    expect(useUi.getState().hotkeyDraft).toBeNull();
  });

  test("hotkeyProblems explains what is missing", () => {
    const blank = newHotkey();
    expect(hotkeyProblems(blank)).toEqual(["Record a shortcut", "Add at least one step"]);
    const chord: Hotkey = { ...newHotkey("c1"), trigger: { type: "chord", leader: "F13", key: "", timeoutMs: 1000 } };
    expect(hotkeyProblems(chord)).toEqual(["Record both the leader and the second key"]);
    const bad: Hotkey = { ...newHotkey("c1"), trigger: { type: "shortcut", accelerator: "Ctrl+" } };
    expect(hotkeyProblems(bad)).toEqual(["The shortcut isn't valid"]);
    const ok: Hotkey = { ...newHotkey("c1"), trigger: { type: "shortcut", accelerator: "F13" } };
    expect(hotkeyProblems(ok)).toEqual([]);
  });
});

describe("hotkeys view", () => {
  test("lists hotkeys; the row switch toggles enabled via save_hotkey; Edit opens the editor", async () => {
    const h = await boot();
    await renderUi(<HotkeysView />);
    const toggle = screen.getByRole("switch", { name: "Enable Jett ult" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    h.clearCalls();
    await actAsync(() => fireEvent.click(toggle));
    await settle(100);
    const saved = h.calls("save_hotkey");
    expect(saved.length).toBe(1);
    expect(saved[0]!.hotkey).toMatchObject({ id: "hk_jett", enabled: false });
    expect(screen.getByRole("switch", { name: "Enable Jett ult" }).getAttribute("aria-checked")).toBe("false");

    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Edit Jett ult" })));
    const dialog = screen.getByRole("dialog", { name: "Edit hotkey" });
    expect((within(dialog).getByLabelText("Name") as HTMLInputElement).value).toBe("Jett ult");
    expect(within(dialog).getByRole("button", { name: /Delete/ })).toBeTruthy();
  });
});
