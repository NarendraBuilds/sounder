import { afterEach, describe, expect, spyOn, test } from "bun:test";
import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { DialogHost } from "../src/components/DialogHost";
import { mockAgentVoiceLines } from "../src/lib/mock/voiceLines";
import { mockAgents } from "../src/lib/mock/explore";
import { useApp } from "../src/store/app";
import { libraryChanged, setLibraryRefreshGap } from "../src/store/events";
import { useLibrary } from "../src/store/library";
import { useToasts } from "../src/store/toasts";
import { useUi } from "../src/store/ui";
import { summaryMessage, useVoiceLineImports, type VoiceLineJob } from "../src/store/voiceLines";
import { ExploreView } from "../src/views/explore/ExploreView";
import { addAllLabel, groupLines, jobAnnouncement, lineMatches, wikiProblem } from "../src/views/explore/AgentVoiceLines";
import { LibraryView } from "../src/views/library/LibraryView";
import { actAsync, boot, renderUi, settle, shutdown, sleep, type Harness } from "./helpers";

afterEach(shutdown);

const JETT = mockAgents().find((a) => a.id === "jett")!;
const JETT_PAGE = mockAgentVoiceLines(JETT);
const KILLS = JETT_PAGE.lines.filter((l) => l.section[0] === "Kills");
const SELECTION = JETT_PAGE.lines.find((l) => l.section[0] === "Agent Selection")!;

/** Render Explore (agents tab state comes from the ui store) with the dialog host. */
async function renderExplore(): Promise<void> {
  await renderUi(
    <>
      <ExploreView />
      <DialogHost />
    </>,
  );
}

/** Boot, open Explore → Agents → `agentId` and wait for its lines (or error) to render. */
async function openPanel(agentId = "jett", setup?: (h: Harness) => void): Promise<Harness> {
  const h = await boot();
  setup?.(h);
  useUi.getState().openAgentVoiceLines(agentId);
  await renderExplore();
  await settle();
  return h;
}

/** Accept the notice up front (as if accepted in an earlier session). */
async function noticeAlreadyAccepted(): Promise<void> {
  await actAsync(() => useApp.getState().updateSettings((d) => void (d.ui.valorantLinesNoticeAccepted = true)));
}

function panel(): HTMLElement {
  return screen.getByRole("region", { name: /voice lines$/ });
}

const escapeRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** The group (card) of the section `title`, found by its heading's toggle ("Kills, 3 lines"). */
function group(title: string): HTMLElement {
  const toggle = within(panel()).getByRole("button", { name: new RegExp(`^${escapeRe(title)}, \\d+ lines?$`) });
  expect(toggle.closest("h3")).toBeTruthy();
  return toggle.closest<HTMLElement>(".vl-group")!;
}

function button(name: string | RegExp, container: HTMLElement = panel()): HTMLButtonElement {
  return within(container).getByRole("button", { name }) as HTMLButtonElement;
}

const inactive = (b: HTMLElement) => b.getAttribute("aria-disabled") === "true";

async function confirm(title: string | RegExp, label: string | RegExp): Promise<void> {
  const dialog = await screen.findByRole("dialog", { name: title });
  await actAsync(() => fireEvent.click(within(dialog).getByRole("button", { name: label })));
}

/** Accept the one-time personal-use notice. */
async function acceptNotice(): Promise<void> {
  await confirm("Valorant voice lines are for personal use", "I understand");
}

/** Click a button the way a keyboard user would: focus it first. */
async function press(b: HTMLElement): Promise<void> {
  b.focus();
  await actAsync(() => fireEvent.click(b));
}

const JETT_URLS = new Set(JETT_PAGE.lines.map((l) => l.audioUrl));
/** Clips imported from Jett's (invented) quotes page. */
const newClips = (h: Harness) => h.mock.state.clips.filter((c) => c.provenance?.sourceId === "valorant-wiki" && JETT_URLS.has(c.provenance.sourceUrl ?? ""));
const toasts = () => useToasts.getState().toasts;

describe("agent voice-line panel", () => {
  test("opens from an agent card with focus on the heading; lines are grouped by wiki section", async () => {
    const h = await boot();
    await renderExplore();
    await actAsync(() => fireEvent.click(screen.getByRole("tab", { name: "VALORANT agents" })));
    h.clearCalls();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /^Jett voice lines \(\d+ in library\)$/ })));
    await settle();
    expect(h.calls("get_agent_voice_lines")).toEqual([{ agentId: "jett", refresh: false }]);

    const heading = screen.getByRole("heading", { name: "Jett voice lines" });
    expect(document.activeElement).toBe(heading);
    const titles = within(panel())
      .getAllByRole("button", { expanded: true })
      .map((b) => b.textContent);
    expect(titles.length).toBe(10);
    expect(titles[0]).toContain("Agent Selection");
    expect(titles).toContainEqual(expect.stringContaining("Abilities › Blade Storm › Enemy Cast"));
    // Sections are headings, not one landmark each; the count is spoken as "N lines".
    expect(within(panel()).queryAllByRole("region").length).toBe(0);
    expect(within(panel()).getByRole("button", { name: "Kills, 3 lines", expanded: true })).toBeTruthy();

    const kills = group("Kills");
    const items = within(kills).getAllByRole("listitem");
    expect(items.length).toBe(3);
    expect(items[0]!.textContent).toContain("“Demo kill line one.”");
    expect(items[0]!.textContent).toContain("Kill / Multi-kill");
    // No transcript on the wiki: the fallback name, and takes are labelled.
    expect(within(group("Other lines")).getByText("Other lines – Jett Demo 1")).toBeTruthy();
    expect(within(group("Buy Phase")).getByText(/take 2/)).toBeTruthy();
    expect(button("Add all 14")).toBeTruthy();

    // Collapsing a section hides its lines.
    const toggle = within(kills).getByRole("button", { name: /Kills/, expanded: true });
    await actAsync(() => fireEvent.click(toggle));
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(within(group("Kills")).queryAllByRole("listitem").length).toBe(0);
  });

  test("the filter matches transcript, section and line type", async () => {
    await openPanel();
    const box = screen.getByRole("searchbox", { name: "Filter voice lines" });
    fireEvent.change(box, { target: { value: "kill" } });
    await settle();
    expect(within(panel()).getAllByRole("listitem").length).toBe(3);
    expect(screen.getByText("3 of 14 lines match")).toBeTruthy();
    expect(button("Add all 3")).toBeTruthy();

    fireEvent.change(box, { target: { value: "spike defused" } });
    await settle();
    const rows = within(panel()).getAllByRole("listitem");
    expect(rows.length).toBe(1);
    expect(rows[0]!.textContent).toContain("Demo spike defused line.");

    // Nothing matches: nothing to add, and nothing claims to be added.
    fireEvent.change(box, { target: { value: "nothing like this" } });
    await settle();
    expect(screen.getByText("No lines match “nothing like this”.")).toBeTruthy();
    const all = button("Add all 0");
    expect(inactive(all)).toBe(true);
    expect(within(panel()).queryByRole("button", { name: "All added" }) === null).toBe(true);
  });

  test("Escape inside a non-empty filter doesn't go back; in an empty one it does", async () => {
    await openPanel();
    const box = screen.getByRole("searchbox", { name: "Filter voice lines" });
    fireEvent.change(box, { target: { value: "kill" } });
    await actAsync(() => fireEvent.keyDown(box, { key: "Escape" }));
    expect(useUi.getState().voiceLinesAgentId).toBe("jett");
    fireEvent.change(box, { target: { value: "" } });
    await actAsync(() => fireEvent.keyDown(box, { key: "Escape" }));
    expect(useUi.getState().voiceLinesAgentId).toBe(null);
  });

  test("preview fetches the bytes from the core; the toggle keeps its name and frees the blob URL", async () => {
    const created: string[] = [];
    const create = spyOn(URL, "createObjectURL").mockImplementation(() => {
      const url = `blob:test/${created.length}`;
      created.push(url);
      return url;
    });
    const revoke = spyOn(URL, "revokeObjectURL").mockImplementation(() => undefined);
    const play = spyOn(HTMLMediaElement.prototype, "play").mockImplementation(() => Promise.resolve());
    const pause = spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => undefined);
    try {
      const h = await openPanel();
      const [a, b] = KILLS;
      const previewA = button(`Preview “${a!.name}”`);
      await actAsync(() => fireEvent.click(previewA));
      await settle();
      expect(h.calls("preview_voice_line")).toEqual([{ agentId: "jett", lineId: a!.id }]);
      expect(previewA.getAttribute("aria-pressed")).toBe("true");
      expect(created).toEqual(["blob:test/0"]);
      expect(play).toHaveBeenCalledTimes(1);

      // Switching to another line stops and frees the first one.
      await actAsync(() => fireEvent.click(button(`Preview “${b!.name}”`)));
      await settle();
      expect(revoke).toHaveBeenCalledWith("blob:test/0");
      expect(pause).toHaveBeenCalledTimes(1);
      expect(previewA.getAttribute("aria-pressed")).toBe("false");
      expect(button(`Preview “${b!.name}”`).getAttribute("aria-pressed")).toBe("true");

      // Pressing it again stops it.
      await actAsync(() => fireEvent.click(button(`Preview “${b!.name}”`)));
      expect(revoke).toHaveBeenCalledWith("blob:test/1");
      expect(button(`Preview “${b!.name}”`).getAttribute("aria-pressed")).toBe("false");
      expect(h.calls("preview_voice_line").length).toBe(2);

      // Leaving the panel while one plays frees it too.
      await actAsync(() => fireEvent.click(previewA));
      await settle();
      await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Back to agents" })));
      expect(revoke).toHaveBeenCalledWith("blob:test/2");
      expect(pause).toHaveBeenCalledTimes(3);
    } finally {
      create.mockRestore();
      revoke.mockRestore();
      play.mockRestore();
      pause.mockRestore();
    }
  });

  test("a preview that fails says why", async () => {
    const h = await openPanel();
    h.mock.state.wikiFailure = "offline";
    await actAsync(() => fireEvent.click(button(`Preview “${SELECTION.name}”`)));
    await settle();
    expect(toasts().some((t) => t.level === "error" && t.message.startsWith(`Couldn't preview “${SELECTION.name}”: Couldn't reach the Valorant Wiki`))).toBe(true);
    expect(button(`Preview “${SELECTION.name}”`).getAttribute("aria-pressed")).toBe("false");
  });

  test("adding one line shows the personal-use notice once, imports it with tags and keeps focus on the row", async () => {
    const h = await openPanel();
    const [first, second] = KILLS;
    const add = button(`Add “${first!.name}”`);
    await press(add);
    const notice = screen.getByRole("dialog", { name: "Valorant voice lines are for personal use" });
    expect(notice.textContent).toContain("© Riot Games");
    expect(notice.textContent).toContain("Valorant Wiki");
    expect(notice.textContent).toContain("personal, non-commercial use");
    expect(notice.textContent).toContain("doesn't host");
    await acceptNotice();
    await settle();

    expect(h.mock.state.settings.ui.valorantLinesNoticeAccepted).toBe(true);
    expect(h.calls("import_voice_lines")).toEqual([{ agentId: "jett", lineIds: [first!.id] }]);
    const clips = newClips(h);
    expect(clips.length).toBe(1);
    expect(clips[0]!.name).toBe("Demo kill line one.");
    expect(clips[0]!.tags).toMatchObject({ category: ["valorant"], agent: ["jett"], role: ["duelist"], lineType: ["kill"], language: ["en"] });
    expect(clips[0]!.provenance?.license).toBe("personalUse");
    // The same button now says Added (still focusable, so focus stays in the row) and the add is announced.
    const added = button(`Added “${first!.name}”`, group("Kills"));
    expect(added).toBe(add);
    expect(inactive(added)).toBe(true);
    expect(document.activeElement).toBe(added);
    expect(toasts().some((t) => t.level === "success" && t.message === `Added “${first!.name}” to your library`)).toBe(true);

    // The notice isn't asked again.
    await actAsync(() => fireEvent.click(button(`Add “${second!.name}”`)));
    await settle();
    expect(screen.queryByRole("dialog") === null).toBe(true);
    expect(newClips(h).length).toBe(2);
  });

  test("another agent's reply says who speaks and is tagged with them; spike lines are flagged misleading", async () => {
    const h = await openPanel();
    await noticeAlreadyAccepted();
    const reply = JETT_PAGE.lines.find((l) => l.speakerId === "sage")!;
    expect(reply).toBeTruthy();
    const row = button(`Add “${reply.name}”`).closest("li")!;
    expect(row.textContent).toContain("spoken by Sage");
    expect(within(group("Kills")).queryByText(/spoken by/)).toBeNull();
    await actAsync(() => fireEvent.click(button(`Add “${reply.name}”`)));
    await settle();
    const spike = JETT_PAGE.lines.find((l) => l.lineType === "spike")!;
    await actAsync(() => fireEvent.click(button(`Add “${spike.name}”`)));
    await settle();

    const byUrl = (url: string) => newClips(h).find((c) => c.provenance?.sourceUrl === url)!;
    const sage = byUrl(reply.audioUrl);
    expect(sage.tags).toMatchObject({ agent: ["sage"], role: ["sentinel"], lineType: ["agent-interaction"] });
    expect(sage.provenance?.attribution).toStartWith("Sage voice line.");
    expect(sage.misleading).toBe(false);
    expect(byUrl(spike.audioUrl).misleading).toBe(true);
    // On Sage's own page the same kind of line is hers: no speaker.
    expect(mockAgentVoiceLines(mockAgents().find((a) => a.id === "sage")!).lines.every((l) => l.speakerId === null)).toBe(true);
  });

  test("declining the notice imports nothing and asks again next time", async () => {
    const h = await openPanel();
    await actAsync(() => fireEvent.click(button(`Add “${SELECTION.name}”`)));
    await confirm("Valorant voice lines are for personal use", "Cancel");
    await settle();
    expect(h.calls("import_voice_lines").length).toBe(0);
    expect(h.mock.state.settings.ui.valorantLinesNoticeAccepted).toBe(false);
    expect(useApp.getState().state?.settings.ui.valorantLinesNoticeAccepted).toBe(false);
    expect(newClips(h).length).toBe(0);
    await actAsync(() => fireEvent.click(button(`Add “${SELECTION.name}”`)));
    expect(screen.getByRole("dialog", { name: "Valorant voice lines are for personal use" })).toBeTruthy();
  });

  test("Show N in Library and the agent card count follow adds", async () => {
    await openPanel("jett");
    await noticeAlreadyAccepted();
    const show = button(/^Show \d+ in Library$/);
    const before = Number(/Show (\d+)/.exec(show.textContent ?? "")![1]);

    await actAsync(() => fireEvent.click(button("Add all 3 in Kills")));
    await settle();
    await settle();
    expect(show.textContent).toBe(`Show ${before + 3} in Library`);
    expect(useApp.getState().state?.libraryVersion).toBeGreaterThan(1);

    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Back to agents" })));
    await settle();
    expect(screen.getByRole("button", { name: `Jett voice lines (${before + 3} in library)` })).toBeTruthy();
  });

  test("a line deleted from the library elsewhere turns back into Add", async () => {
    const h = await openPanel();
    await noticeAlreadyAccepted();
    await actAsync(() => fireEvent.click(button(`Add “${SELECTION.name}”`)));
    await settle();
    expect(button(`Added “${SELECTION.name}”`)).toBeTruthy();
    const clip = newClips(h)[0]!;
    await actAsync(() => h.mock.invoke("delete_clips", { clipIds: [clip.id] }));
    await settle();
    await settle();
    expect(button(`Add “${SELECTION.name}”`)).toBeTruthy();
  });

  test("a section's Add all shows progress and marks every line Added", async () => {
    const h = await openPanel("jett", (h) => {
      h.mock.state.holdVoiceLines = true;
    });
    const sectionAdd = button("Add all 3 in Kills", group("Kills"));
    await press(sectionAdd);
    await acceptNotice();
    await settle();

    expect(h.mock.state.heldVoiceLines).toBe(2); // two downloads at a time
    const bar = screen.getByRole("progressbar", { name: "Adding voice lines" });
    expect(bar.getAttribute("max")).toBe("3");
    expect(panel().querySelector(".vl-progress")!.textContent).toContain("0 of 3");
    expect(within(panel()).getByRole("status").textContent).toBe("Adding “Kills” (Jett): 3 lines");
    // Other adds wait for the job, but their buttons stay focusable.
    expect(inactive(button("Add all 11"))).toBe(true);
    expect(inactive(button(`Add “${SELECTION.name}”`))).toBe(true);
    expect(document.activeElement).toBe(button("Adding Kills", group("Kills")));

    await actAsync(() => h.mock.state.releaseVoiceLines());
    await settle();
    expect(screen.queryByRole("progressbar") === null).toBe(true);
    for (const l of KILLS) expect(button(`Added “${l.name}”`, group("Kills"))).toBeTruthy();
    expect(newClips(h).length).toBe(3);
    const done = button("All of Kills added", group("Kills"));
    expect(done).toBe(sectionAdd);
    expect(document.activeElement).toBe(done);
    expect(toasts().some((t) => t.level === "success" && t.message === "Added 3 Jett voice lines")).toBe(true);
  });

  test("Add all confirms the count; Cancel stops the job, adds nothing and puts focus back", async () => {
    const h = await openPanel("jett", (h) => {
      h.mock.state.holdVoiceLines = true;
    });
    const addAll = button("Add all 14");
    await press(addAll);
    await acceptNotice();
    const dialog = screen.getByRole("dialog", { name: "Add all Jett voice lines?" });
    expect(dialog.textContent).toContain("about 14 voice lines");
    expect(dialog.textContent).toContain("two at a time");
    await confirm("Add all Jett voice lines?", "Add 14");
    await settle();
    expect(h.calls("import_voice_lines")[0]!.lineIds.length).toBe(14);
    expect(screen.getByRole("progressbar", { name: "Adding voice lines" })).toBeTruthy();

    await press(button("Cancel"));
    await settle();
    expect(h.calls("cancel_voice_line_import").length).toBe(1);
    expect(screen.queryByRole("progressbar") === null).toBe(true);
    expect(newClips(h).length).toBe(0);
    expect(button("Add all 14")).toBe(addAll);
    expect(document.activeElement).toBe(addAll);
    expect(toasts().some((t) => t.message.startsWith("Stopped."))).toBe(true);
  });

  test("a filtered Add all asks about the matching lines only", async () => {
    const h = await openPanel();
    await noticeAlreadyAccepted();
    fireEvent.change(screen.getByRole("searchbox", { name: "Filter voice lines" }), { target: { value: "spike" } });
    await settle();
    await actAsync(() => fireEvent.click(button("Add all 2")));
    const dialog = screen.getByRole("dialog", { name: "Add 2 matching lines?" });
    expect(dialog.textContent).toContain("about 2 voice lines");
    await confirm("Add 2 matching lines?", "Add 2");
    await settle();
    expect(h.calls("import_voice_lines")).toEqual([{ agentId: "jett", lineIds: JETT_PAGE.lines.filter((l) => l.lineType === "spike").map((l) => l.id) }]);
    expect(button("All added")).toBeTruthy();
  });

  test("leaving during a bulk add keeps its progress and Cancel; the re-opened panel shows the queued lines", async () => {
    const h = await openPanel("jett", (h) => {
      h.mock.state.holdVoiceLines = true;
    });
    await noticeAlreadyAccepted();
    await actAsync(() => fireEvent.click(button("Add all 3 in Kills")));
    await settle();
    expect(h.mock.state.heldVoiceLines).toBe(2);

    // Escape goes back to the grid, which still shows the job.
    await actAsync(() => fireEvent.keyDown(screen.getByRole("heading", { name: "Jett voice lines" }), { key: "Escape" }));
    expect(useUi.getState().voiceLinesAgentId).toBe(null);
    expect(screen.getByRole("progressbar", { name: "Adding voice lines" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Cancel" })).toBeTruthy();

    // Back in: progress, Cancel and Adding… for the queued lines; nothing can be added twice.
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /^Jett voice lines/ })));
    await settle();
    expect(screen.getByRole("progressbar", { name: "Adding voice lines" })).toBeTruthy();
    expect(button("Cancel")).toBeTruthy();
    for (const l of KILLS) expect(inactive(button(`Adding “${l.name}”`, group("Kills")))).toBe(true);
    expect(inactive(button("Add all 11"))).toBe(true);
    expect(inactive(button("Adding Kills"))).toBe(true);

    await actAsync(() => h.mock.state.releaseVoiceLines());
    await settle();
    await settle();
    expect(screen.queryByRole("progressbar") === null).toBe(true);
    for (const l of KILLS) expect(button(`Added “${l.name}”`, group("Kills"))).toBeTruthy();
    expect(h.calls("import_voice_lines").length).toBe(1);
    expect(toasts().some((t) => t.message === "Added 3 Jett voice lines")).toBe(true);
  });

  test("another agent's job shows in this panel and blocks adds here (Cancel stops every import)", async () => {
    const h = await openPanel("jett", (h) => {
      h.mock.state.holdVoiceLines = true;
    });
    await noticeAlreadyAccepted();
    await actAsync(() => fireEvent.click(button("Add all 3 in Kills")));
    await settle();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Back to agents" })));
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /^Sova voice lines/ })));
    await settle();
    expect(panel().querySelector(".vl-progress")!.textContent).toContain("Adding “Kills” (Jett): 0 of 3");
    expect(inactive(button("Add all 14"))).toBe(true);
    await actAsync(() => fireEvent.click(button("Add all 14")));
    expect(screen.queryByRole("dialog") === null).toBe(true);
    expect(h.calls("import_voice_lines").length).toBe(1);
  });

  test("Cancel in the agent grid puts focus on the agent's card", async () => {
    const h = await openPanel("jett", (h) => {
      h.mock.state.holdVoiceLines = true;
    });
    await noticeAlreadyAccepted();
    await actAsync(() => fireEvent.click(button("Add all 3 in Kills")));
    await settle();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Back to agents" })));
    await settle();
    await press(screen.getByRole("button", { name: "Cancel" }));
    await settle();
    expect(h.calls("cancel_voice_line_import").length).toBe(1);
    expect(screen.queryByRole("progressbar") === null).toBe(true);
    expect(document.activeElement).toBe(screen.getByRole("button", { name: /^Jett voice lines/ }));
  });

  test("one download limit for every add; another agent's Cancel says it stops a single add too", async () => {
    const h = await openPanel("sova", (h) => {
      h.mock.state.holdVoiceLines = true;
    });
    await noticeAlreadyAccepted();
    const sovaLine = mockAgentVoiceLines(mockAgents().find((a) => a.id === "sova")!).lines.find((l) => l.section[0] === "Agent Selection")!;
    await actAsync(() => fireEvent.click(button(`Add “${sovaLine.name}”`)));
    await settle();
    expect(h.mock.state.heldVoiceLines).toBe(1);
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Back to agents" })));
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: /^Jett voice lines/ })));
    await settle();
    await actAsync(() => fireEvent.click(button("Add all 3 in Kills")));
    await settle();
    // Two downloads at a time across both calls (the core's shared limit), not two per call.
    expect(h.mock.state.heldVoiceLines).toBe(2);
    const progress = panel().querySelector<HTMLElement>(".vl-progress")!;
    expect(progress.textContent).toContain("Cancel also stops 1 other line being added.");
    const cancel = button("Cancel");
    expect(cancel.getAttribute("aria-describedby")).toBe(within(progress).getByText(/Cancel also stops/).id);

    await press(cancel);
    await settle();
    expect(screen.queryByRole("progressbar") === null).toBe(true);
    expect(h.mock.state.clips.some((c) => c.provenance?.sourceUrl === sovaLine.audioUrl)).toBe(false);
    expect(toasts().some((t) => t.level === "info" && t.message === `Stopped adding “${sovaLine.name}”`)).toBe(true);
    expect(toasts().some((t) => t.message.startsWith("Stopped. Added 0 Jett voice lines"))).toBe(true);
  });

  test("a dropped connection during a bulk add fails each line with the reason; Reload clears them", async () => {
    const h = await openPanel();
    await noticeAlreadyAccepted();
    h.mock.state.wikiFailure = "offline";
    await actAsync(() => fireEvent.click(button("Add all 3 in Kills")));
    await settle();
    expect(newClips(h).length).toBe(0);
    expect(toasts().some((t) => t.level === "warning" && t.message.startsWith("Added 0 Jett voice lines (3 failed). First problem: Couldn't reach the Valorant Wiki"))).toBe(true);
    for (const l of KILLS) {
      const retry = button(`Retry “${l.name}”`, group("Kills"));
      const reason = document.getElementById(retry.getAttribute("aria-describedby")!)!;
      expect(reason.textContent).toStartWith("Couldn't reach the Valorant Wiki");
    }

    h.mock.state.wikiFailure = null;
    await press(button("Reload from the Valorant Wiki"));
    await settle();
    for (const l of KILLS) expect(button(`Add “${l.name}”`, group("Kills"))).toBeTruthy();
    expect(within(group("Kills")).queryByText(/Couldn't reach the Valorant Wiki/) === null).toBe(true);
  });

  test("progress events for another agent don't touch this panel", async () => {
    const h = await openPanel();
    await actAsync(() => h.mock.state.emit("app://voice-line-import", { agentId: "sova", result: { lineId: SELECTION.id, status: "imported", clipId: "c_other", error: null }, done: 1, total: 1 }));
    await actAsync(() => h.mock.state.emit("app://voice-line-import", { agentId: "sova", result: { lineId: KILLS[0]!.id, status: "failed", clipId: null, error: "Nope" }, done: 1, total: 1 }));
    expect(button(`Add “${SELECTION.name}”`)).toBeTruthy();
    expect(button(`Add “${KILLS[0]!.name}”`)).toBeTruthy();
    expect(within(panel()).queryByText("Nope") === null).toBe(true);
  });

  test("failed lines show why, can be retried, and the bulk toast names the problem", async () => {
    const h = await openPanel();
    await noticeAlreadyAccepted();
    const [one, two, three] = KILLS;
    h.mock.state.voiceLineFailures.set(two!.id, "Download failed (HTTP 404)");
    await actAsync(() => fireEvent.click(button("Add all 3 in Kills")));
    await settle();

    expect(toasts().some((t) => t.level === "warning" && t.message === "Added 2 Jett voice lines (1 failed). Problem: Download failed (HTTP 404)")).toBe(true);
    expect(button(`Added “${one!.name}”`)).toBeTruthy();
    expect(button(`Added “${three!.name}”`)).toBeTruthy();
    const retry = button(`Retry “${two!.name}”`, group("Kills"));
    expect(retry.textContent).toBe("Retry");
    const reason = within(group("Kills")).getByText("Download failed (HTTP 404)");
    expect(retry.getAttribute("aria-describedby")).toBe(reason.id);
    expect(newClips(h).length).toBe(2);

    // A single add that fails says so in an error toast.
    await actAsync(() => fireEvent.click(retry));
    await settle();
    expect(toasts().some((t) => t.level === "error" && t.message === `Couldn't add “${two!.name}”: Download failed (HTTP 404)`)).toBe(true);

    // Retry once the wiki has the file again.
    h.mock.state.voiceLineFailures.clear();
    await actAsync(() => fireEvent.click(button(`Retry “${two!.name}”`)));
    await settle();
    expect(button(`Added “${two!.name}”`)).toBeTruthy();
    expect(within(group("Kills")).queryByText("Download failed (HTTP 404)") === null).toBe(true);
    expect(newClips(h).length).toBe(3);
  });

  test("lines already in the library show Added and are skipped by Add all", async () => {
    const h = await boot();
    // Accepted before: no notice this time.
    await noticeAlreadyAccepted();
    await h.mock.invoke("import_voice_lines", { agentId: "jett", lineIds: [SELECTION.id] });
    expect(newClips(h).length).toBe(1);

    useUi.getState().openAgentVoiceLines("jett");
    await renderExplore();
    await settle();
    expect(button(`Added “${SELECTION.name}”`, group("Agent Selection"))).toBeTruthy();
    expect(within(panel()).queryByRole("button", { name: `Add “${SELECTION.name}”` }) === null).toBe(true);

    h.clearCalls();
    await actAsync(() => fireEvent.click(button("Add all 13")));
    await confirm("Add all Jett voice lines?", "Add 13");
    await settle();
    expect(h.calls("import_voice_lines")[0]!.lineIds).not.toContain(SELECTION.id);
    expect(newClips(h).length).toBe(14);
    expect(inactive(button("All added"))).toBe(true);
  });

  test("an agent without lines on the wiki gets an empty state", async () => {
    await openPanel("hush");
    expect(screen.getByText("No voice lines for Hush yet")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Check again" })).toBeTruthy();
    expect(screen.queryByRole("searchbox", { name: "Filter voice lines" }) === null).toBe(true);
  });

  test("offline: says so and retries", async () => {
    const h = await openPanel("jett", (h) => {
      h.mock.state.wikiFailure = "offline";
    });
    const alert = within(panel()).getByRole("alert");
    expect(alert.textContent).toContain("Can't reach the Valorant Wiki");
    h.mock.state.wikiFailure = null;
    await actAsync(() => fireEvent.click(within(alert).getByRole("button", { name: "Try again" })));
    await settle();
    expect(within(panel()).queryByRole("alert") === null).toBe(true);
    expect(within(panel()).getAllByRole("listitem").length).toBe(14);
    expect(h.calls("get_agent_voice_lines").at(-1)).toEqual({ agentId: "jett", refresh: true });
  });

  test("a failed Reload keeps the list already loaded", async () => {
    const h = await openPanel();
    h.mock.state.wikiFailure = "offline";
    const reload = button("Reload from the Valorant Wiki");
    await press(reload);
    await settle();
    expect(within(panel()).getByRole("alert").textContent).toContain("Can't reach the Valorant Wiki");
    expect(within(panel()).getAllByRole("listitem").length).toBe(14);
    expect(screen.getByRole("searchbox", { name: "Filter voice lines" })).toBeTruthy();
    expect(document.activeElement).toBe(reload);

    h.mock.state.wikiFailure = null;
    await actAsync(() => fireEvent.click(within(within(panel()).getByRole("alert")).getByRole("button", { name: "Try again" })));
    await settle();
    expect(within(panel()).queryByRole("alert") === null).toBe(true);
    expect(within(panel()).getAllByRole("listitem").length).toBe(14);
  });

  test("a changed wiki page and a disabled source get their own messages", async () => {
    await openPanel("jett", (h) => {
      h.mock.state.wikiFailure = "changed";
    });
    expect(within(panel()).getByRole("alert").textContent).toContain("The Valorant Wiki page changed");
    shutdown();

    await openPanel("jett", (h) => {
      h.mock.state.wikiFailure = "disabled";
    });
    const alert = within(panel()).getByRole("alert");
    expect(alert.textContent).toContain("Voice lines are switched off");
    await actAsync(() => fireEvent.click(within(alert).getByRole("button", { name: "View sources" })));
    expect(useUi.getState().exploreTab).toBe("sources");
  });

  test("Back returns focus to the agent card; Show in Library filters the Library", async () => {
    await openPanel();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Back to agents" })));
    await settle();
    expect(useUi.getState().voiceLinesAgentId).toBe(null);
    const card = screen.getByRole("button", { name: /^Jett voice lines/ });
    expect(document.activeElement).toBe(card);

    await actAsync(() => fireEvent.click(card));
    await settle();
    await actAsync(() => fireEvent.click(button(/^Show \d+ in Library$/)));
    expect(useUi.getState().view).toBe("library");
    expect(useLibrary.getState().query.facets).toEqual({ category: ["valorant"], agent: ["jett"] });
  });

  test("Escape outside the filter goes back", async () => {
    await openPanel();
    await actAsync(() => fireEvent.keyDown(screen.getByRole("heading", { name: "Jett voice lines" }), { key: "Escape" }));
    expect(useUi.getState().voiceLinesAgentId).toBe(null);
  });
});

describe("library empty state", () => {
  test("an agent filter with no clips links to that agent's voice lines", async () => {
    await boot();
    useLibrary.getState().setQuery({ facets: { category: ["valorant"], agent: ["hush"] } });
    await renderUi(<LibraryView />);
    await settle();
    expect(screen.getByText("No clips match")).toBeTruthy();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Get Hush voice lines" })));
    expect(useUi.getState()).toMatchObject({ view: "explore", exploreTab: "agents", voiceLinesAgentId: "hush" });
  });

  test("a Valorant search with no matches links to Explore → Agents", async () => {
    await boot();
    useLibrary.getState().setQuery({ text: "zzzz no such clip", facets: { category: ["valorant"] } });
    await renderUi(<LibraryView />);
    await waitFor(() => expect(screen.getByText("No clips match")).toBeTruthy());
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Browse voice lines in Explore → Agents" })));
    expect(useUi.getState()).toMatchObject({ view: "explore", exploreTab: "agents", voiceLinesAgentId: null });
  });

  test("an empty library links to the voice lines too", async () => {
    const h = await boot();
    h.mock.state.clips.length = 0;
    await actAsync(() => useLibrary.getState().refresh());
    await renderUi(<LibraryView />);
    await settle();
    expect(screen.getByText("Your library is empty")).toBeTruthy();
    await actAsync(() => fireEvent.click(screen.getByRole("button", { name: "Valorant voice lines" })));
    expect(useUi.getState()).toMatchObject({ view: "explore", exploreTab: "agents", voiceLinesAgentId: null });
  });
});

describe("library change events", () => {
  test("app://library-changed updates the app state's library version", async () => {
    const h = await boot();
    const v = useApp.getState().state!.libraryVersion;
    await actAsync(() => h.mock.state.bumpLibrary());
    await settle();
    expect(useApp.getState().state!.libraryVersion).toBe(v + 1);
  });

  test("a burst of changes is coalesced into one more refetch", async () => {
    const h = await boot();
    setLibraryRefreshGap(30);
    h.clearCalls();
    await actAsync(async () => {
      const runs = [libraryChanged(10), libraryChanged(11), libraryChanged(12), libraryChanged(13)];
      await Promise.all(runs);
    });
    expect(h.calls("query_clips").length).toBe(2);
    expect(h.calls("get_taxonomy").length).toBe(2);
    expect(useApp.getState().state!.libraryVersion).toBe(13);
    // Later changes refetch at once again.
    await actAsync(() => libraryChanged(14));
    expect(h.calls("query_clips").length).toBe(3);
    await sleep(0);
  });
});

describe("voice-line helpers", () => {
  test("wikiProblem keys on the core's messages", () => {
    expect(wikiProblem("Couldn't reach the Valorant Wiki (timed out). Check your connection and try again.")).toBe("offline");
    expect(wikiProblem("The Valorant Wiki page changed and Sounder can't read it right now (no audio).")).toBe("changed");
    expect(wikiProblem("Valorant Wiki (Fandom) – Voice lines is switched off in Sounder's source list (kill-switch).")).toBe("disabled");
    expect(wikiProblem("Unknown agent: nobody")).toBe("other");
  });

  test("groupLines keeps page order; lineMatches needs every word", () => {
    const groups = groupLines(JETT_PAGE.lines);
    expect(groups.map((g) => g.title).slice(0, 2)).toEqual(["Agent Selection", "Abilities › Updraft"]);
    expect(groups.reduce((n, g) => n + g.lines.length, 0)).toBe(JETT_PAGE.lines.length);
    const kill = JETT_PAGE.lines.find((l) => l.lineType === "kill")!;
    expect(lineMatches(kill, "", "")).toBe(true);
    expect(lineMatches(kill, "kills one", "Kill / Multi-kill")).toBe(true);
    expect(lineMatches(kill, "kills spike", "Kill / Multi-kill")).toBe(false);
  });

  test("the bulk status only changes every tenth of the job", () => {
    const ids = new Set(Array.from({ length: 600 }, (_, i) => `l${i}`));
    const job = (finished: number, cancelling = false): VoiceLineJob => ({
      agentId: "jett",
      agentName: "Jett",
      label: "all Jett lines",
      ids,
      finished: new Set([...ids].slice(0, finished)),
      cancelling,
    });
    expect(jobAnnouncement(null)).toBe("");
    expect(jobAnnouncement(job(0))).toBe("Adding all Jett lines: 600 lines");
    expect(jobAnnouncement(job(59))).toBe(jobAnnouncement(job(0)));
    expect(jobAnnouncement(job(60))).toBe("Adding all Jett lines: 10% done");
    expect(jobAnnouncement(job(119))).toBe("Adding all Jett lines: 10% done");
    expect(jobAnnouncement(job(300, true))).toBe("Cancelling…");
    const texts = new Set(Array.from({ length: 601 }, (_, n) => jobAnnouncement(job(n))));
    expect(texts.size).toBe(11);
  });

  test("addAllLabel tells no matches, adding and all added apart", () => {
    expect(addAllLabel(14, 14, false)).toBe("Add all 14");
    expect(addAllLabel(0, 0, false)).toBe("Add all 0");
    expect(addAllLabel(3, 0, true)).toBe("Adding…");
    expect(addAllLabel(3, 0, false)).toBe("All added");
  });

  test("summaryMessage names the first problem and a cancel", () => {
    const r = (status: "imported" | "failed", error: string | null = null) => ({ lineId: "x", status, clipId: null, error });
    expect(summaryMessage("Jett", { agentId: "jett", results: [r("imported")], imported: 1, skipped: 0, failed: 0, cancelled: false })).toBe("Added 1 Jett voice line");
    expect(summaryMessage("Jett", { agentId: "jett", results: [r("failed", "A"), r("failed", "B")], imported: 0, skipped: 1, failed: 2, cancelled: true })).toBe(
      "Stopped. Added 0 Jett voice lines (1 already in your library, 2 failed). First problem: A",
    );
  });

  test("the import store keeps pending lines and the job across panels", () => {
    const s = () => useVoiceLineImports.getState();
    s().begin("jett", ["a", "b"], { agentName: "Jett", label: "all Jett lines" });
    expect([...s().pending.jett!]).toEqual(["a", "b"]);
    s().apply("jett", { lineId: "a", status: "failed", clipId: null, error: "E" });
    s().apply("sova", { lineId: "b", status: "imported", clipId: "c", error: null });
    expect(s().failed.jett).toEqual({ a: "E" });
    expect(s().job!.finished.size).toBe(1);
    expect(s().pending.jett!.has("b")).toBe(true);
    s().end("jett", ["a", "b"]);
    expect(s().job).toBe(null);
    expect(s().pending.jett!.size).toBe(0);
  });
});
