/** Audio regressions: the clip queue, device hotplug, the default-playback warning and preset auditions. */
import { afterEach, describe, expect, test } from "bun:test";
import { act, fireEvent, screen, within } from "@testing-library/react";
import type { AudioDevices, Clip, PlaybackEvent } from "../src/bindings";
import { createMockBackend, type MockBackend } from "../src/lib/mock";
import { tick } from "../src/lib/mock/handlers-playback";
import type { MockState } from "../src/lib/mock/state";
import { NowPlaying } from "../src/shell/NowPlaying";
import { useApp } from "../src/store/app";
import { useData } from "../src/store/data";
import { usePlayback } from "../src/store/live";
import { CableStep, MicStep } from "../src/views/onboarding/steps";
import { AudioPanel, virtualDefaultOutput } from "../src/views/settings/AudioPanel";
import { PresetEditor } from "../src/views/voice/PresetEditor";
import { actAsync, boot, renderUi, settle, shutdown, TEST_MOCK_OPTIONS } from "./helpers";

afterEach(shutdown);

const CABLE_INPUT = "CABLE Input (VB-Audio Virtual Cable)";

function ev(state: PlaybackEvent["state"], voiceId: number, clipId: string): PlaybackEvent {
  return { clipId, voiceId, state, posMs: 0, durMs: 1000 };
}

function clipNamed(s: MockState, name: string): Clip {
  const clip = s.clips.find((c) => c.name === name);
  if (!clip) throw new Error(`seed clip missing: ${name}`);
  return clip;
}

/** Make `name` a queue-policy clip and turn the spam guard off. */
function queueClip(s: MockState, name: string): Clip {
  s.settings.playback.spamGuard.enabled = false;
  const clip = clipNamed(s, name);
  const queued: Clip = { ...clip, settings: { ...clip.settings, overlap: "queue", playbackMode: "playRestart" } };
  s.replaceClip(queued);
  return queued;
}

/** Mock devices with the virtual cable input as the Windows default playback device. */
function cableIsDefault(devices: AudioDevices): AudioDevices {
  return { ...devices, outputs: devices.outputs.map((d) => ({ ...d, isDefault: d.name === CABLE_INPUT })) };
}

describe("playback queue store", () => {
  test("a queued voice that is dropped leaves the queue (stop all, panic, stop others)", () => {
    const p = usePlayback.getState();
    p.clear();
    p.apply(ev("playing", 1, "a"));
    p.apply(ev("queued", 2, "b"));
    expect(usePlayback.getState().queued.map((q) => q.voiceId)).toEqual([2]);
    p.apply(ev("stopped", 2, "b"));
    p.apply(ev("stopped", 1, "a"));
    expect(usePlayback.getState().queued).toEqual([]);
    expect(usePlayback.getState().voices).toEqual({});
  });

  test("queue entries are per voice, and a voice keeps its id when it starts", () => {
    const p = usePlayback.getState();
    p.clear();
    p.apply(ev("playing", 1, "a"));
    p.apply(ev("queued", 2, "b"));
    p.apply(ev("queued", 3, "b"));
    p.apply(ev("queued", 3, "b"));
    expect(usePlayback.getState().queued.map((q) => q.voiceId)).toEqual([2, 3]);
    p.apply(ev("stopped", 1, "a"));
    p.apply(ev("playing", 2, "b"));
    expect(usePlayback.getState().queued.map((q) => q.voiceId)).toEqual([3]);
    expect(Object.keys(usePlayback.getState().voices)).toEqual(["2"]);
  });
});

describe("mock clip queue", () => {
  let mock: MockBackend | null = null;
  afterEach(() => mock?.dispose());

  async function collect(m: MockBackend): Promise<PlaybackEvent[]> {
    const events: PlaybackEvent[] = [];
    await m.listen("app://playback", (e) => events.push(e));
    return events;
  }

  test("queued voices get their own ids, start with them, and report stopped when dropped", async () => {
    let clock = 1_000_000;
    mock = createMockBackend({ ...TEST_MOCK_OPTIONS, now: () => clock });
    const s = mock.state;
    const events = await collect(mock);
    const bed = clipNamed(s, "Think Music");
    const a = queueClip(s, "Vine Boom");
    const b = queueClip(s, "Bruh");

    expect((await mock.invoke("play_clip", { clipId: bed.id })).type).toBe("started");
    expect((await mock.invoke("play_clip", { clipId: a.id })).type).toBe("queued");
    expect((await mock.invoke("play_clip", { clipId: b.id })).type).toBe("queued");
    await Promise.resolve();
    const queued = events.filter((e) => e.state === "queued");
    expect(queued.map((e) => e.clipId)).toEqual([a.id, b.id]);
    const [qa, qb] = queued.map((e) => e.voiceId);
    expect(new Set([qa, qb, events[0]!.voiceId]).size).toBe(3);

    // Stopping one queued clip announces its queued voice.
    await mock.invoke("stop_clip", { clipId: b.id });
    await Promise.resolve();
    expect(events.at(-1)).toMatchObject({ clipId: b.id, voiceId: qb, state: "stopped" });

    // When the bed ends, the queued clip starts with the id it was queued with.
    clock += 31_000;
    tick(s);
    await Promise.resolve();
    expect(events.some((e) => e.state === "playing" && e.voiceId === qa && e.clipId === a.id)).toBe(true);

    // Stop all and panic drop the queue with a stopped event per voice.
    expect((await mock.invoke("play_clip", { clipId: b.id })).type).toBe("queued");
    await mock.invoke("stop_all", {});
    expect((await mock.invoke("play_clip", { clipId: bed.id })).type).toBe("started");
    expect((await mock.invoke("play_clip", { clipId: b.id })).type).toBe("queued");
    await mock.invoke("panic", {});
    await Promise.resolve();
    expect(s.queue).toEqual([]);
    const ui = usePlayback.getState();
    ui.clear();
    for (const e of events) ui.apply(e);
    expect(usePlayback.getState().queued).toEqual([]);
    expect(usePlayback.getState().voices).toEqual({});
  });
});

describe("now playing", () => {
  test("the queued badge clears when Stop all drops the queue", async () => {
    const h = await boot();
    const bed = clipNamed(h.mock.state, "Think Music");
    const clip = queueClip(h.mock.state, "Vine Boom");
    await renderUi(<NowPlaying />);
    await actAsync(() => h.mock.invoke("play_clip", { clipId: bed.id }));
    await actAsync(() => h.mock.invoke("play_clip", { clipId: clip.id }));
    expect(screen.getByText("1 queued")).toBeTruthy();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Stop all" })));
    await settle();
    expect(screen.queryByText(/queued/) === null).toBe(true);
    expect((screen.getByRole("button", { name: "Stop all" }) as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("audio devices", () => {
  test("app://devices (hotplug) replaces the device list", async () => {
    const h = await boot();
    const before = useApp.getState().devices!;
    const headset = { ...before.inputs[0]!, name: "USB Headset Microphone", isDefault: false };
    await act(async () => {
      h.mock.state.emit("app://devices", { ...before, inputs: [...before.inputs, headset] });
      await Promise.resolve();
    });
    expect(useApp.getState().devices?.inputs.map((d) => d.name)).toContain("USB Headset Microphone");
  });

  test("Settings warns when the virtual cable is the Windows default playback device", async () => {
    const h = await boot();
    await renderUi(<AudioPanel />);
    await settle();
    expect(screen.queryByText(/is your Windows default playback device/) === null).toBe(true);

    const devices = cableIsDefault(h.mock.state.devices());
    h.mock.state.devices = () => devices;
    await act(async () => {
      h.mock.state.emit("app://devices", devices);
      await Promise.resolve();
    });
    const alert = screen.getByText(/is your Windows default playback device/).closest("[role=alert]") as HTMLElement;
    expect(alert.textContent).toContain(CABLE_INPUT);
    expect(alert.textContent).toMatch(/choose your headphones as the default/);
    h.clearCalls();
    await actAsync(() => fireEvent.click(within(alert).getByRole("button", { name: /Windows sound settings/ })));
    expect(h.calls("open_sound_settings").length).toBe(1);
  });

  test("a default playback device that only looks virtual does not raise the warning", async () => {
    const h = await boot();
    const base = h.mock.state.devices();
    const surround = { ...base.outputs[0]!, name: "Speakers (HyperX Virtual Surround Sound)", isDefault: true, isVirtual: true };
    const devices: AudioDevices = { ...base, outputs: [...base.outputs.map((d) => ({ ...d, isDefault: false })), surround] };
    expect(virtualDefaultOutput(devices, CABLE_INPUT)).toBeNull();
    expect(virtualDefaultOutput(cableIsDefault(base), CABLE_INPUT)?.name).toBe(CABLE_INPUT);
    expect(virtualDefaultOutput(cableIsDefault(base), null)).toBeNull();

    h.mock.state.devices = () => devices;
    await renderUi(<AudioPanel />);
    await act(async () => {
      h.mock.state.emit("app://devices", devices);
      await Promise.resolve();
    });
    await settle();
    expect(screen.queryByText(/is your Windows default playback device/) === null).toBe(true);
  });

  test("onboarding's virtual-mic step warns about a virtual default output; the mic step suggests a headset", async () => {
    const h = await boot({ onboardingComplete: false });
    const devices = cableIsDefault(h.mock.state.devices());
    await act(async () => {
      h.mock.state.emit("app://devices", devices);
      await Promise.resolve();
    });
    const cable = await renderUi(<CableStep />);
    expect(screen.getByRole("alert").textContent).toContain(`“${CABLE_INPUT}” is your Windows default playback device`);
    cable.unmount();
    await renderUi(<MicStep />);
    expect(screen.getByText(/Use a headset/).textContent).toMatch(/no echo cancellation/);
  });
});

describe("preset audition", () => {
  test("the editor says the chain is heard while editing when voice FX is off", async () => {
    const h = await boot();
    const preset = useData.getState().presets.find((p) => p.builtin)!;
    expect(useApp.getState().state?.settings.voice.fxEnabled).toBe(false);
    const view = await renderUi(<PresetEditor preset={preset} onClose={() => undefined} />);
    expect(screen.getByRole("note").textContent).toMatch(/Voice FX is off, but this chain is on while the editor is open/);
    view.unmount();

    await actAsync(() => h.mock.invoke("set_fx_enabled", { enabled: true }));
    await settle();
    expect(useApp.getState().state?.settings.voice.fxEnabled).toBe(true);
    await renderUi(<PresetEditor preset={preset} onClose={() => undefined} />);
    expect(screen.queryByRole("note") === null).toBe(true);
  });

  test("hiding the window stops the audition, showing it resumes, closing reverts last", async () => {
    const h = await boot();
    const preset = useData.getState().presets.find((p) => p.builtin)!;
    const setVisibility = (v: DocumentVisibilityState) => {
      Object.defineProperty(document, "visibilityState", { value: v, configurable: true });
      document.dispatchEvent(new Event("visibilitychange"));
    };
    const chains = () => h.calls("audition_chain").map((c) => (c as { chain: unknown }).chain);
    try {
      h.clearCalls();
      const view = await renderUi(<PresetEditor preset={preset} onClose={() => undefined} />);
      await settle();
      expect(chains()).toEqual([preset.chain]);

      await actAsync(() => setVisibility("hidden"));
      await settle();
      expect(chains().at(-1)).toBeNull();
      await actAsync(() => setVisibility("visible"));
      await settle();
      expect(chains().at(-1)).toEqual(preset.chain);

      // Closing right after a send: the revert is issued only after the send finished.
      view.unmount();
      await settle();
      expect(chains().at(-1)).toBeNull();
    } finally {
      Object.defineProperty(document, "visibilityState", { value: "visible", configurable: true });
    }
  });
});
