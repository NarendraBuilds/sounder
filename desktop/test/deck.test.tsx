import { afterEach, describe, expect, test } from "bun:test";
import { act, fireEvent, screen, within } from "@testing-library/react";
import type { PairingInfo } from "../src/bindings";
import { DialogHost } from "../src/components/DialogHost";
import { useApp } from "../src/store/app";
import { useToasts } from "../src/store/toasts";
import { useUi } from "../src/store/ui";
import { DeckView, groupFingerprint, parsePort } from "../src/views/deck/DeckView";
import { MAX_RENEWALS_PER_ADDRESS_SET, PRIVATE_NETWORK_FIX, changedHosts, groupCode, qrDataUrl } from "../src/views/deck/PairingPanel";
import { actAsync, boot, renderUi, settle, shutdown, type Harness } from "./helpers";

afterEach(shutdown);

/** Boot with the deck server switched on. */
async function bootDeck(options: Parameters<typeof boot>[0] = {}): Promise<Harness> {
  const h = await boot(options);
  if (!h.mock.state.settings.deck.enabled) {
    h.mock.state.settings.deck.enabled = true;
    await act(async () => {
      await useApp.getState().load();
    });
  }
  return h;
}

function fakePairing(expiresInMs: number): PairingInfo {
  return {
    code: "ABCD2345",
    uri: "sounder://pair?v=1&c=ABCD2345",
    qrSvg: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><rect width="1" height="1"/></svg>',
    expiresAt: Date.now() + expiresInMs,
    hosts: ["192.168.1.42"],
    port: 47990,
    fingerprintShort: "3F9A 1C0B",
  };
}

function pairedCount(): number {
  return useApp.getState().state?.deck.pairedDevices.length ?? 0;
}

describe("deck pairing", () => {
  test("Pair a phone shows the QR, code and a live countdown", async () => {
    const h = await bootDeck({ autoPairAfterMs: null });
    await renderUi(<DeckView />);
    h.clearCalls();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /Pair a phone/ })));
    await settle();
    expect(h.calls("begin_pairing")).toEqual([{}]);

    const qr = screen.getByRole("img", { name: /Pairing QR code/ }) as HTMLImageElement;
    expect(qr.getAttribute("src")?.startsWith("data:image/svg+xml")).toBe(true);
    const code = useUi.getState().pairing?.code ?? "";
    expect(code.length).toBeGreaterThan(0);
    expect(screen.getByLabelText(`Pairing code ${code.split("").join(" ")}`).textContent).toBe(groupCode(code));
    const timer = screen.getByRole("timer");
    expect(timer.textContent).toMatch(/^[45]:\d\d$/);
  });

  test("the countdown ticks down and expiry returns to the call to action", async () => {
    await bootDeck({ autoPairAfterMs: null });
    await renderUi(<DeckView />);
    await actAsync(() => useUi.setState({ pairing: fakePairing(1_400) }));
    const timer = screen.getByRole("timer");
    expect(timer.textContent).toBe("0:02");
    expect(timer.getAttribute("aria-label")).toBe("Expires in 0:02");

    await settle(600);
    expect(screen.getByRole("timer").textContent).toBe("0:01");

    // Ticks every 250 ms: expiry (at +1.4 s) is noticed well within another 1.2 s.
    await settle(1_200);
    expect(screen.queryByRole("timer") === null).toBe(true);
    expect(useUi.getState().pairing).toBeNull();
    expect(screen.getByRole("button", { name: /Pair a phone/ })).toBeTruthy();
    expect(useToasts.getState().toasts.some((t) => /expired/i.test(t.message))).toBe(true);
  });

  test("Cancel pairing calls cancel_pairing and closes the window", async () => {
    const h = await bootDeck({ autoPairAfterMs: null });
    await renderUi(<DeckView />);
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /Pair a phone/ })));
    await settle();
    h.clearCalls();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /Cancel pairing/ })));
    await settle();
    expect(h.calls("cancel_pairing")).toEqual([{}]);
    expect(screen.queryByRole("timer") === null).toBe(true);
    expect(h.mock.state.pairing).toBeNull();
  });

  test("a phone completing pairing closes the window and lists the new device", async () => {
    await bootDeck({ autoPairAfterMs: 40 });
    await renderUi(<DeckView />);
    const before = pairedCount();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /Pair a phone/ })));
    // The mock "scans" the QR 40 ms after begin_pairing and emits the new app state.
    await settle(200);
    expect(pairedCount()).toBe(before + 1);
    expect(useUi.getState().pairing).toBeNull();
    expect(screen.queryByRole("timer") === null).toBe(true);
    const list = screen.getByRole("list", { name: "Paired devices" });
    expect(list.querySelectorAll("li").length).toBe(before + 1);
  });

  test("a Public network profile is flagged with the fix; the hint names it too", async () => {
    const h = await bootDeck({ autoPairAfterMs: null });
    await renderUi(<DeckView />);
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /Pair a phone/ })));
    await settle();
    expect(screen.queryByRole("alert") === null).toBe(true);
    expect(screen.getByText(/treats the network as Private \(not Public\)/)).toBeTruthy();

    h.mock.state.deck.publicNetwork = true;
    await actAsync(() => h.mock.state.emitState());
    await settle();
    const alert = screen.getByRole("alert");
    expect(alert.textContent).toContain("Public");
    expect(alert.textContent).toContain(PRIVATE_NETWORK_FIX);
    expect(PRIVATE_NETWORK_FIX).toBe("Settings → Network & internet → Wi-Fi/Ethernet → your network → Network profile type → Private");
  });

  test("the pairing code is renewed once when the PC's address changes", async () => {
    const h = await bootDeck({ autoPairAfterMs: null });
    await renderUi(<DeckView />);
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /Pair a phone/ })));
    await settle();
    expect(useUi.getState().pairing?.hosts).toEqual(["192.168.1.42"]);
    h.clearCalls();

    // DHCP gave the PC a new address while the QR code was on screen.
    h.mock.state.deck.addresses = ["192.168.1.57"];
    await actAsync(() => h.mock.state.emitState());
    await settle(300);
    expect(h.calls("begin_pairing")).toEqual([{}]);
    expect(useUi.getState().pairing?.hosts).toEqual(["192.168.1.57"]);
    expect(screen.getByText("192.168.1.57:" + useUi.getState().pairing?.port)).toBeTruthy();

    // Unchanged state does not renew again.
    await actAsync(() => h.mock.state.emitState());
    await settle(300);
    expect(h.calls("begin_pairing")).toEqual([{}]);
  });

  test("a renewal that comes back with stale hosts is retried once, never in a loop", async () => {
    const h = await bootDeck({ autoPairAfterMs: null });
    await renderUi(<DeckView />);
    // The server's network cache still has no address when the window opens.
    h.mock.state.pairingHosts = [];
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /Pair a phone/ })));
    await settle(600);
    expect(useUi.getState().pairing?.hosts).toEqual([]);
    expect(h.calls("begin_pairing").length).toBe(1 + MAX_RENEWALS_PER_ADDRESS_SET);

    // The cache catches up: one more renewal for the new set gets the right hosts.
    h.clearCalls();
    h.mock.state.pairingHosts = null;
    h.mock.state.deck.addresses = ["192.168.1.20"];
    await actAsync(() => h.mock.state.emitState());
    await settle(300);
    expect(h.calls("begin_pairing").length).toBe(1);
    expect(useUi.getState().pairing?.hosts).toEqual(["192.168.1.20"]);
  });

  test("changedHosts compares the code's hosts with the listening server's", () => {
    const pairing = fakePairing(60_000);
    expect(changedHosts(pairing, undefined)).toBeNull();
    expect(changedHosts(pairing, { listening: true, addresses: ["192.168.1.42"] })).toBeNull();
    expect(changedHosts(pairing, { listening: false, addresses: ["10.0.0.5"] })).toBeNull();
    expect(changedHosts(pairing, { listening: true, addresses: [] })).toBeNull();
    expect(changedHosts(pairing, { listening: true, addresses: ["10.0.0.5"] })).toEqual(["10.0.0.5"]);
    expect(changedHosts(pairing, { listening: true, addresses: ["192.168.1.42", "10.0.0.5"] })).toEqual(["192.168.1.42", "10.0.0.5"]);
  });

  test("the button is disabled while the deck server is off", async () => {
    const h = await boot();
    h.mock.state.settings.deck.enabled = false;
    await act(async () => {
      await useApp.getState().load();
    });
    await renderUi(<DeckView />);
    expect((screen.getByRole("button", { name: /Pair a phone/ }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText("Turn on the deck server below first.")).toBeTruthy();
  });
});

describe("paired devices and server settings", () => {
  test("Revoke asks for confirmation, then revokes and reloads", async () => {
    const h = await bootDeck({ autoPairAfterMs: null });
    const device = h.mock.state.deck.pairedDevices[0];
    if (!device) throw new Error("no seeded paired device");
    await renderUi(
      <>
        <DeckView />
        <DialogHost />
      </>,
    );
    h.clearCalls();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: `Revoke ${device.name}` })));
    const confirm = screen.getByRole("dialog", { name: `Revoke ${device.name}?` });
    await actAsync(() => fireEvent.click(within(confirm).getByRole("button", { name: "Revoke" })));
    await settle();
    expect(h.calls("revoke_device")).toEqual([{ deviceId: device.id }]);
    expect(h.calls("get_app_state").length).toBeGreaterThan(0);
    expect(screen.queryByRole("button", { name: `Revoke ${device.name}` }) === null).toBe(true);
  });

  test("an invalid port is rejected with a warning; a valid one is saved", async () => {
    const h = await bootDeck({ autoPairAfterMs: null });
    await renderUi(<DeckView />);
    const port = screen.getByLabelText("Port") as HTMLInputElement;
    const original = port.value;
    h.clearCalls();
    fireEvent.change(port, { target: { value: "80" } });
    await actAsync(() => fireEvent.blur(port));
    expect(h.calls("update_settings")).toEqual([]);
    expect(useToasts.getState().toasts.some((t) => t.level === "warning" && /port/i.test(t.message))).toBe(true);
    expect((screen.getByLabelText("Port") as HTMLInputElement).value).toBe(original);

    fireEvent.change(port, { target: { value: "48000" } });
    await actAsync(() => fireEvent.keyDown(port, { key: "Enter" }));
    await settle();
    const saves = h.calls("update_settings");
    expect(saves.length).toBe(1);
    expect(saves[0]!.settings.deck.port).toBe(48000);
    expect(h.mock.state.settings.deck.port).toBe(48000);
  });

  test("pure helpers", () => {
    expect(parsePort("8080")).toBe(8080);
    expect(parsePort(" 1024 ")).toBe(1024);
    for (const bad of ["80", "65536", "12.5", "-1", "", "abc"]) expect(parsePort(bad)).toBeNull();
    expect(groupFingerprint("3f9a1c0b7e")).toBe("3F9A 1C0B 7E");
    expect(groupCode("ABCD2345")).toBe("ABCD 2345");
    expect(groupCode("ABC")).toBe("ABC");
    const url = qrDataUrl('<svg a="1"/>');
    expect(url.startsWith("data:image/svg+xml;charset=utf-8,")).toBe(true);
    expect(decodeURIComponent(url.split(",")[1]!)).toBe('<svg a="1"/>');
  });
});
