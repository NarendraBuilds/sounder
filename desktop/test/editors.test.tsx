import { afterEach, describe, expect, test } from "bun:test";
import { act, fireEvent, screen, within } from "@testing-library/react";
import type { Clip, EffectSpec, Preset } from "../src/bindings";
import { buildClipPatch, draftFromClip } from "../src/lib/patch";
import { useData } from "../src/store/data";
import { useLibrary } from "../src/store/library";
import { ClipEditor } from "../src/views/editor/ClipEditor";
import { AUDITION_DEBOUNCE_MS, PresetEditor } from "../src/views/voice/PresetEditor";
import { actAsync, boot, renderUi, settle, shutdown } from "./helpers";

afterEach(shutdown);

function firstPageClip(): Clip {
  const clip = useLibrary.getState().page?.clips[0];
  if (!clip) throw new Error("library page is empty");
  return clip;
}

async function openEditor(clip: Clip) {
  await renderUi(<ClipEditor />);
  await actAsync(() => useLibrary.getState().openEditor(clip.id));
  return screen.getByRole("dialog");
}

describe("clip editor", () => {
  test("edits become one minimal update_clip patch", async () => {
    const h = await boot();
    const clip = firstPageClip();
    const dialog = await openEditor(clip);
    const save = within(dialog).getByRole("button", { name: "Save" }) as HTMLButtonElement;
    expect(save.disabled).toBe(true);

    fireEvent.change(within(dialog).getByLabelText("Name"), { target: { value: "  Renamed clip  " } });
    fireEvent.change(within(dialog).getByLabelText("Volume"), { target: { value: "-6" } });
    expect(save.disabled).toBe(false);
    h.clearCalls();
    await actAsync(() => fireEvent.click(save));

    const calls = h.calls("update_clip");
    expect(calls.length).toBe(1);
    const { clipId, patch } = calls[0]!;
    expect(clipId).toBe(clip.id);
    expect(patch.name).toBe("Renamed clip");
    expect(patch.settings?.volumeDb).toBe(-6);
    // Untouched fields are left out of the patch.
    expect(patch.contentRating).toBeNull();
    expect(patch.tags).toBeNull();
    expect(patch.transcript).toBeNull();
    expect(h.mock.state.clips.find((c) => c.id === clip.id)?.name).toBe("Renamed clip");
    await settle();
    expect((within(screen.getByRole("dialog")).getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(true);
  });

  test("Revert discards the draft; Escape closes the drawer", async () => {
    await boot();
    const clip = firstPageClip();
    const dialog = await openEditor(clip);
    const name = within(dialog).getByLabelText("Name") as HTMLInputElement;
    fireEvent.change(name, { target: { value: "Something else" } });
    await actAsync(() => fireEvent.click(within(dialog).getByRole("button", { name: "Revert" })));
    expect((within(dialog).getByLabelText("Name") as HTMLInputElement).value).toBe(clip.name);
    await actAsync(() => fireEvent.keyDown(dialog, { key: "Escape" }));
    expect(screen.queryByRole("dialog") === null).toBe(true);
    expect(useLibrary.getState().editingId).toBeNull();
  });

  test("Transcribe calls transcribe_clip when whisper is configured", async () => {
    const h = await boot();
    h.mock.state.settings.integrations.whisperCliPath = "C:/tools/whisper-cli.exe";
    h.mock.state.settings.integrations.whisperModelPath = "C:/tools/ggml-base.en.bin";
    await act(async () => {
      await useData.getState().loadTools();
    });
    const clip = firstPageClip();
    const dialog = await openEditor(clip);
    h.clearCalls();
    await actAsync(() => fireEvent.click(within(dialog).getByRole("button", { name: /Transcribe/ })));
    await settle();
    expect(h.calls("transcribe_clip")).toEqual([{ clipId: clip.id }]);
  });

  test("buildClipPatch: no change -> null; cleared transcript -> empty string", async () => {
    await boot();
    const clip = { ...firstPageClip(), transcript: "hello there" };
    expect(buildClipPatch(clip, draftFromClip(clip))).toBeNull();
    const cleared = buildClipPatch(clip, { ...draftFromClip(clip), transcript: "   " });
    expect(cleared?.transcript).toBe("");
    const blankName = buildClipPatch(clip, { ...draftFromClip(clip), name: "  " });
    expect(blankName).toBeNull();
  });
});

describe("preset editor", () => {
  function presetWithPitch(): Preset {
    const p = useData.getState().presets.find((x) => x.chain.effects.some((e) => e.type === "pitchShift") && !x.requiresGpu);
    if (!p) throw new Error("no pitch preset seeded");
    return p;
  }

  test("auditions on open, debounces param edits into audition_chain, and resets on close", async () => {
    const h = await boot();
    const preset = presetWithPitch();
    h.clearCalls();
    const view = await renderUi(<PresetEditor preset={preset} onClose={() => undefined} />);
    expect(h.calls("audition_chain")).toEqual([{ chain: preset.chain }]);

    const group = screen.getByRole("group", { name: "Pitch shift parameters" });
    const pitch = within(group).getByLabelText("Pitch");
    fireEvent.change(pitch, { target: { value: "-3" } });
    fireEvent.change(pitch, { target: { value: "-7" } });
    expect(h.calls("audition_chain").length).toBe(1);
    await settle(AUDITION_DEBOUNCE_MS + 40);

    const calls = h.calls("audition_chain");
    expect(calls.length).toBe(2);
    const shifted = calls[1]!.chain!.effects.find((e): e is Extract<EffectSpec, { type: "pitchShift" }> => e.type === "pitchShift");
    expect(shifted?.semitones).toBe(-7);
    // Latency badge reflects the audition result.
    expect(screen.getByTitle("Algorithmic latency of this chain").textContent).toMatch(/ms/);

    view.unmount();
    await settle();
    expect(h.calls("audition_chain").at(-1)).toEqual({ chain: null });
  });

  test("Save as new preset (built-in) prompts for a name and saves a custom copy", async () => {
    const h = await boot();
    const preset = presetWithPitch();
    let closed = false;
    const { DialogHost } = await import("../src/components/DialogHost");
    await renderUi(
      <>
        <PresetEditor preset={preset} onClose={() => (closed = true)} />
        <DialogHost />
      </>,
    );
    const pitch = within(screen.getByRole("group", { name: "Pitch shift parameters" })).getByLabelText("Pitch");
    fireEvent.change(pitch, { target: { value: "2" } });
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /Save as new/ })));
    const prompt = screen.getByRole("dialog");
    const input = within(prompt).getByLabelText("Preset name") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "My chipmunk" } });
    await actAsync(() => fireEvent.click(within(prompt).getByRole("button", { name: "Save preset" })));
    await settle();

    const saved = h.calls("save_preset");
    expect(saved.length).toBe(1);
    expect(saved[0]!.preset).toMatchObject({ id: "", name: "My chipmunk", builtin: false });
    const fx = saved[0]!.preset.chain.effects.find((e): e is Extract<EffectSpec, { type: "pitchShift" }> => e.type === "pitchShift");
    expect(fx?.semitones).toBe(2);
    expect(h.calls("set_active_preset").length).toBe(1);
    expect(closed).toBe(true);
  });
});
