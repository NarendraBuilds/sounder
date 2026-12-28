import { afterEach, describe, expect, test } from "bun:test";
import { fireEvent, screen, within } from "@testing-library/react";
import { App } from "../src/App";
import { useApp } from "../src/store/app";
import { useData } from "../src/store/data";
import { completeOnboarding, ONBOARDING_STEPS } from "../src/views/onboarding/Onboarding";
import { actAsync, boot, renderUi, settle, shutdown } from "./helpers";

afterEach(shutdown);

function heading(): string {
  return screen.getByRole("heading", { level: 1 }).textContent ?? "";
}

async function next() {
  await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /^Next/ })));
  await settle();
}

describe("onboarding", () => {
  test("first run shows the wizard instead of the main window", async () => {
    await boot({ onboardingComplete: false });
    await renderUi(<App />);
    await settle();
    expect(heading()).toBe(ONBOARDING_STEPS[0].title);
    expect(screen.getByText(`Step 1 of ${ONBOARDING_STEPS.length}`)).toBeTruthy();
    expect(screen.queryByRole("navigation", { name: "Main" }) === null).toBe(true);
    expect((screen.getByRole("button", { name: "Back" }) as HTMLButtonElement).disabled).toBe(true);
  });

  test("walking all seven steps saves choices as they are made and Finish shows the app", async () => {
    const h = await boot({ onboardingComplete: false });
    await renderUi(<App />);
    await settle();
    const noiseBefore = h.mock.state.settings.audio.noiseSuppression;

    // 1 → 2: mic & meter. Toggles save immediately.
    await next();
    expect(heading()).toBe(ONBOARDING_STEPS[1].title);
    h.clearCalls();
    await actAsync(() => fireEvent.click(screen.getByRole("switch", { name: /Noise suppression/ })));
    await settle();
    expect(h.calls("update_settings").at(-1)?.settings.audio.noiseSuppression).toBe(!noiseBefore);

    // Back returns to the previous step.
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Back" })));
    expect(heading()).toBe(ONBOARDING_STEPS[0].title);
    await next();

    // 3: game. Picking a profile shows its setup hint.
    await next();
    expect(heading()).toBe(ONBOARDING_STEPS[2].title);
    const game = screen.getByRole("radiogroup", { name: "Game" });
    await actAsync(() => fireEvent.click(within(game).getByRole("radio", { name: /VALORANT/ })));
    expect(within(game).getByRole("radio", { name: /VALORANT/ }).getAttribute("aria-checked")).toBe("true");
    expect(screen.getByText(/Competitive profile/)).toBeTruthy();

    // 4: preset. Choosing one activates it and turns FX on.
    await next();
    expect(heading()).toBe(ONBOARDING_STEPS[3].title);
    const preset = useData.getState().presets.find((p) => p.builtin && !p.requiresGpu);
    if (!preset) throw new Error("no built-in preset");
    h.clearCalls();
    await actAsync(() => fireEvent.click(within(screen.getByRole("radiogroup", { name: "Voice preset" })).getByRole("radio", { name: preset.name })));
    await settle();
    expect(h.calls("set_active_preset")).toEqual([{ presetId: preset.id }]);
    expect(h.calls("set_fx_enabled")).toEqual([{ enabled: true }]);

    // 5: push-to-talk. Sounder PTT mode shows the key recorder.
    await next();
    expect(heading()).toBe(ONBOARDING_STEPS[4].title);
    fireEvent.change(screen.getByLabelText("When should your mic be on?"), { target: { value: "sounderPtt" } });
    await settle();
    expect(useApp.getState().state?.settings.audio.gateMode).toBe("sounderPtt");
    const recorder = screen.getByRole("button", { name: /^Push-to-talk key:/ });
    await actAsync(() => fireEvent.click(recorder));
    await actAsync(() => fireEvent.keyDown(recorder, { code: "F14", key: "F14" }));
    await settle();
    expect(h.mock.state.settings.hotkeys.pushToTalk).toBe("F14");
    expect(screen.getByText(/Hold F14 to talk/)).toBeTruthy();

    // 6: optional deck pairing, then 7: summary.
    await next();
    expect(heading()).toBe(ONBOARDING_STEPS[5].title);
    await next();
    expect(heading()).toBe(ONBOARDING_STEPS[6].title);
    expect(screen.getByRole("list", { name: "Setup summary" })).toBeTruthy();

    h.clearCalls();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /Finish setup/ })));
    await settle();
    const saves = h.calls("update_settings");
    expect(saves.length).toBe(1);
    expect(saves[0]!.settings.ui.onboardingComplete).toBe(true);
    expect(h.mock.state.settings.ui.onboardingComplete).toBe(true);
    expect(screen.getByRole("navigation", { name: "Main" })).toBeTruthy();
  });

  test("Skip setup asks first, then completes onboarding", async () => {
    const h = await boot({ onboardingComplete: false });
    await renderUi(<App />);
    await settle();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Skip setup" })));
    const confirm = screen.getByRole("dialog", { name: "Skip setup?" });
    await actAsync(() => fireEvent.click(within(confirm).getByRole("button", { name: "Skip" })));
    await settle();
    expect(h.mock.state.settings.ui.onboardingComplete).toBe(true);
    expect(screen.getByRole("navigation", { name: "Main" })).toBeTruthy();
  });

  test("completeOnboarding cancels an open pairing window first", async () => {
    const h = await boot({ onboardingComplete: false, autoPairAfterMs: null });
    if (!h.mock.state.settings.deck.enabled) {
      h.mock.state.settings.deck.enabled = true;
      await actAsync(() => useApp.getState().load());
    }
    const { useUi } = await import("../src/store/ui");
    await actAsync(() => useUi.getState().beginPairing());
    expect(useUi.getState().pairing).not.toBeNull();
    h.clearCalls();
    let ok = false;
    await actAsync(async () => {
      ok = await completeOnboarding();
    });
    expect(ok).toBe(true);
    expect(h.calls("cancel_pairing")).toEqual([{}]);
    expect(useUi.getState().pairing === null).toBe(true);
    expect(h.calls("update_settings").at(-1)?.settings.ui.onboardingComplete).toBe(true);
  });
});
