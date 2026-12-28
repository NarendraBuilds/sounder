import { afterEach, describe, expect, test } from "bun:test";
import { fireEvent, screen } from "@testing-library/react";
import type { UpdateProgress } from "../src/bindings";
import { MOCK_UPDATE_BYTES, sampleUpdate } from "../src/lib/mock/handlers-updates";
import { TopBar } from "../src/shell/TopBar";
import { useToasts } from "../src/store/toasts";
import { useUi } from "../src/store/ui";
import { progressFraction, scheduleStartupUpdateCheck, useUpdates } from "../src/store/updates";
import { SettingsView } from "../src/views/settings/SettingsView";
import { progressLabel } from "../src/views/settings/UpdatesSection";
import { actAsync, boot, renderUi, settle, shutdown } from "./helpers";

afterEach(shutdown);

/** Settings → Interface & About, with the top bar (for the update button). */
async function openAbout(): Promise<void> {
  useUi.getState().openSettings("ui");
  await renderUi(
    <>
      <TopBar />
      <SettingsView />
    </>,
  );
}

const checkButton = () => screen.getByRole("button", { name: "Check for updates" });

describe("updates", () => {
  test("checking when up to date says so", async () => {
    const h = await boot();
    await openAbout();
    await actAsync(() => fireEvent.click(checkButton()));
    await settle();
    expect(h.calls("check_for_update").length).toBe(1);
    expect(screen.getByText("You're on the latest version (0.1.0-mock).")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Install and restart" })).toBeNull();
    expect(screen.queryByRole("button", { name: /Update to/ })).toBeNull();
  });

  test("an available update installs with download progress, then the app runs the new version", async () => {
    const h = await boot({ availableUpdate: sampleUpdate() });
    await openAbout();
    await actAsync(() => fireEvent.click(checkButton()));
    await settle();
    expect(screen.getByText("Sounder 0.2.0 is available.")).toBeTruthy();
    expect(screen.getByLabelText("Release notes").textContent).toContain("Faster clip import");
    expect(screen.getByRole("button", { name: /Update to 0\.2\.0/ })).toBeTruthy();

    const seen: UpdateProgress[] = [];
    const unsub = useUpdates.subscribe((s, prev) => {
      if (s.progress && s.progress !== prev.progress) seen.push(s.progress);
    });
    h.clearCalls();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Install and restart" })));
    await settle();
    unsub();

    expect(h.calls("install_update").length).toBe(1);
    expect(seen[0]).toEqual({ phase: "downloading", downloaded: 0, total: null });
    expect(seen.filter((p) => p.phase === "downloading" && p.total === MOCK_UPDATE_BYTES).length).toBe(8);
    expect(seen.at(-1)).toEqual({ phase: "installing", downloaded: MOCK_UPDATE_BYTES, total: MOCK_UPDATE_BYTES });
    // The mock "restarts" into 0.2.0 (the real app relaunches and reloads the UI).
    expect(screen.getByText("You're on the latest version (0.2.0).")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Update to/ })).toBeNull();
  });

  test("the progress bar shows the download and then the install", async () => {
    await boot();
    await openAbout();
    const update = sampleUpdate();
    await actAsync(() => useUpdates.setState({ status: "installing", update, progress: { phase: "downloading", downloaded: 2_000_000, total: 8_000_000 } }));
    const bar = screen.getByLabelText("Update progress") as HTMLProgressElement;
    expect(bar.value).toBe(0.25);
    expect(screen.getByText("Downloading… 2.0 MB of 8.0 MB")).toBeTruthy();
    // No install button while installing, and checking is disabled.
    expect(screen.queryByRole("button", { name: "Install and restart" })).toBeNull();
    expect((checkButton() as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByRole("button", { name: /Updating/ })).toBeTruthy();

    await actAsync(() => useUpdates.getState().setProgress({ phase: "installing", downloaded: 8_000_000, total: 8_000_000 }));
    expect(screen.getByText(/Installing… Sounder will close and restart/)).toBeTruthy();
  });

  test("a failed check shows the error", async () => {
    const h = await boot();
    h.mock.state.updateCheckError = "Couldn't reach GitHub to check for updates. Check your internet connection and try again.";
    await openAbout();
    await actAsync(() => fireEvent.click(checkButton()));
    await settle();
    expect(screen.getByRole("alert").textContent).toContain("Couldn't reach GitHub");
    expect(useUpdates.getState().status).toBe("error");

    // Trying again once the network is back clears it.
    h.mock.state.updateCheckError = null;
    await actAsync(() => fireEvent.click(checkButton()));
    await settle();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByText("You're on the latest version (0.1.0-mock).")).toBeTruthy();
  });

  test("a failed install shows the error and offers the install again", async () => {
    const h = await boot({ availableUpdate: sampleUpdate() });
    h.mock.state.updateInstallError = "The downloaded update failed its signature check, so it was not installed.";
    await openAbout();
    await actAsync(() => fireEvent.click(checkButton()));
    await settle();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Install and restart" })));
    await settle();
    expect(screen.getByRole("alert").textContent).toContain("signature check");
    expect(screen.queryByLabelText("Update progress")).toBeNull();
    expect(screen.getByRole("button", { name: "Install and restart" })).toBeTruthy();
    expect(h.mock.state.version).toBe("0.1.0-mock");
  });

  test("the startup check runs when enabled and announces an update", async () => {
    const h = await boot({ availableUpdate: sampleUpdate() });
    await openAbout();
    h.clearCalls();
    await actAsync(() => void scheduleStartupUpdateCheck(0));
    await settle(5);
    expect(h.calls("check_for_update").length).toBe(1);
    expect(useToasts.getState().toasts.some((t) => t.level === "info" && t.message.includes("Sounder 0.2.0 is available"))).toBe(true);
    expect(screen.getByRole("button", { name: /Update to 0\.2\.0/ })).toBeTruthy();
  });

  test("the startup check is silent when it fails or finds nothing", async () => {
    const h = await boot();
    h.mock.state.updateCheckError = "Couldn't reach GitHub to check for updates.";
    await openAbout();
    await actAsync(() => void scheduleStartupUpdateCheck(0));
    await settle(5);
    expect(h.calls("check_for_update").length).toBe(1);
    expect(useUpdates.getState().status).toBe("idle");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(useToasts.getState().toasts).toEqual([]);
  });

  test("turning the startup check off saves the setting and skips the check", async () => {
    const h = await boot({ availableUpdate: sampleUpdate() });
    await openAbout();
    const toggle = screen.getByRole("switch", { name: /Check for updates when Sounder starts/ });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    h.clearCalls();
    await actAsync(() => fireEvent.click(toggle));
    await settle();
    const saves = h.calls("update_settings");
    expect(saves.length).toBe(1);
    expect(saves[0]!.settings.ui.checkForUpdates).toBe(false);
    expect(h.mock.state.settings.ui.checkForUpdates).toBe(false);

    await actAsync(() => void scheduleStartupUpdateCheck(0));
    await settle(5);
    expect(h.calls("check_for_update")).toEqual([]);
    expect(screen.queryByRole("button", { name: /Update to/ })).toBeNull();
  });

  test("progress helpers", () => {
    expect(progressFraction(null)).toBeNull();
    expect(progressFraction({ phase: "downloading", downloaded: 5, total: null })).toBeNull();
    expect(progressFraction({ phase: "downloading", downloaded: 5, total: 10 })).toBe(0.5);
    expect(progressFraction({ phase: "installing", downloaded: 10, total: 10 })).toBe(1);
    expect(progressLabel(null)).toBe("Starting the download…");
    expect(progressLabel({ phase: "downloading", downloaded: 1_500_000, total: null })).toBe("Downloading… 1.5 MB");
  });
});
