import { afterEach, describe, expect, test } from "bun:test";
import { fireEvent, screen } from "@testing-library/react";
import { useUi } from "../src/store/ui";
import { SETTINGS_DEBOUNCE_MS } from "../src/views/settings/saver";
import { SettingsView } from "../src/views/settings/SettingsView";
import { actAsync, boot, renderUi, settle, shutdown } from "./helpers";

afterEach(shutdown);

describe("settings", () => {
  test("switches save immediately with the full settings object", async () => {
    const h = await boot();
    await renderUi(<SettingsView />);
    const before = h.mock.state.settings.audio.noiseSuppression;
    h.clearCalls();
    await actAsync(() => fireEvent.click(screen.getByRole("switch", { name: /Noise suppression/ })));
    await settle();
    const saves = h.calls("update_settings");
    expect(saves.length).toBe(1);
    expect(saves[0]!.settings.audio.noiseSuppression).toBe(!before);
    // Everything else is sent unchanged.
    expect(saves[0]!.settings.audio.micGainDb).toBe(h.mock.state.settings.audio.micGainDb);
    expect(h.mock.state.settings.audio.noiseSuppression).toBe(!before);
    expect(screen.getByRole("switch", { name: /Noise suppression/ }).getAttribute("aria-checked")).toBe(String(!before));
  });

  test("slider drags are debounced into one save with the final value", async () => {
    const h = await boot();
    await renderUi(<SettingsView />);
    h.clearCalls();
    const gain = screen.getByLabelText("Mic gain");
    fireEvent.change(gain, { target: { value: "3" } });
    fireEvent.change(gain, { target: { value: "4.5" } });
    fireEvent.change(gain, { target: { value: "6" } });
    expect(h.calls("update_settings")).toEqual([]);
    await settle(SETTINGS_DEBOUNCE_MS + 60);
    const saves = h.calls("update_settings");
    expect(saves.length).toBe(1);
    expect(saves[0]!.settings.audio.micGainDb).toBe(6);
    expect(h.mock.state.settings.audio.micGainDb).toBe(6);
  });

  test("a pending slider edit rides along with an immediate save in the same section", async () => {
    const h = await boot();
    await renderUi(<SettingsView />);
    const noiseBefore = h.mock.state.settings.audio.noiseSuppression;
    h.clearCalls();
    fireEvent.change(screen.getByLabelText("Mic gain"), { target: { value: "-4" } });
    await actAsync(() => fireEvent.click(screen.getByRole("switch", { name: /Noise suppression/ })));
    await settle(SETTINGS_DEBOUNCE_MS + 60);
    const saves = h.calls("update_settings");
    expect(saves.length).toBe(1);
    expect(saves[0]!.settings.audio.micGainDb).toBe(-4);
    expect(saves[0]!.settings.audio.noiseSuppression).toBe(!noiseBefore);
    expect(h.mock.state.settings.audio.micGainDb).toBe(-4);
  });

  test("unmounting flushes pending slider edits", async () => {
    const h = await boot();
    const view = await renderUi(<SettingsView />);
    h.clearCalls();
    fireEvent.change(screen.getByLabelText("Gate release"), { target: { value: "420" } });
    view.unmount();
    await settle();
    const saves = h.calls("update_settings");
    expect(saves.length).toBe(1);
    expect(saves[0]!.settings.audio.gateReleaseMs).toBe(420);
  });

  test("mix volumes go through set_volume, not update_settings", async () => {
    const h = await boot();
    await renderUi(<SettingsView />);
    h.clearCalls();
    fireEvent.change(screen.getByLabelText("Soundboard volume"), { target: { value: "-12" } });
    await settle(120);
    expect(h.calls("set_volume")).toEqual([{ target: "soundboard", db: -12 }]);
    expect(h.calls("update_settings")).toEqual([]);
  });

  test("tabs switch sections", async () => {
    await boot();
    await renderUi(<SettingsView />);
    const tabs = screen.getByRole("tablist", { name: "Settings sections" });
    expect(tabs.querySelector('[aria-selected="true"]')?.textContent).toContain("Audio");
    await actAsync(() => fireEvent.click(screen.getByRole("tab", { name: /Profiles/ })));
    expect(useUi.getState().settingsTab).toBe("profiles");
    expect(screen.getByRole("tab", { name: /Profiles/ }).getAttribute("aria-selected")).toBe("true");
    expect(screen.getByRole("tabpanel")).toBeTruthy();
  });

  test("a failed save rolls back and reports an error", async () => {
    const h = await boot();
    await renderUi(<SettingsView />);
    const before = h.mock.state.settings.audio.noiseSuppression;
    // Make the next update_settings fail.
    const original = h.mock.invoke.bind(h.mock);
    h.mock.invoke = ((cmd: string, args: unknown) => (cmd === "update_settings" ? Promise.reject(new Error("disk full")) : original(cmd as never, args as never))) as typeof h.mock.invoke;
    await actAsync(() => fireEvent.click(screen.getByRole("switch", { name: /Noise suppression/ })));
    await settle();
    expect(screen.getByRole("switch", { name: /Noise suppression/ }).getAttribute("aria-checked")).toBe(String(before));
    const { useToasts } = await import("../src/store/toasts");
    expect(useToasts.getState().toasts.some((t) => t.level === "error" && t.message.includes("disk full"))).toBe(true);
  });
});
