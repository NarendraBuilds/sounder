import { afterEach, describe, expect, test } from "bun:test";
import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { DialogHost } from "../src/components/DialogHost";
import { mockAgentVoiceLines } from "../src/lib/mock/voiceLines";
import { mockAgents } from "../src/lib/mock/explore";
import { useApp } from "../src/store/app";
import { useLibrary } from "../src/store/library";
import { useToasts } from "../src/store/toasts";
import { useUi } from "../src/store/ui";
import { ExploreView } from "../src/views/explore/ExploreView";
import { groupLines, lineMatches, wikiProblem } from "../src/views/explore/AgentVoiceLines";
import { LibraryView } from "../src/views/library/LibraryView";
import { actAsync, boot, renderUi, settle, shutdown, type Harness } from "./helpers";

afterEach(shutdown);

const JETT = mockAgents().find((a) => a.id === "jett")!;
const JETT_PAGE = mockAgentVoiceLines(JETT);

/** Boot, open Explore → Agents → `agentId` and wait for its lines (or error) to render. */
async function openPanel(agentId = "jett", setup?: (h: Harness) => void): Promise<Harness> {
  const h = await boot();
  setup?.(h);
  useUi.getState().openAgentVoiceLines(agentId);
  await renderUi(
    <>
      <ExploreView />
      <DialogHost />
    </>,
  );
  await settle();
  return h;
}

function panel(): HTMLElement {
  return screen.getByRole("region", { name: /voice lines$/ });
}

function group(title: string): HTMLElement {
  return within(panel()).getByRole("region", { name: title });
}

async function confirm(title: string | RegExp, label: string | RegExp): Promise<void> {
  const dialog = await screen.findByRole("dialog", { name: title });
  await actAsync(() => fireEvent.click(within(dialog).getByRole("button", { name: label })));
}

/** Accept the one-time personal-use notice. */
async function acceptNotice(): Promise<void> {
  await confirm("Valorant voice lines are for personal use", "I understand");
}

const JETT_URLS = new Set(JETT_PAGE.lines.map((l) => l.audioUrl));
/** Clips imported from Jett's (invented) quotes page. */
const newClips = (h: Harness) => h.mock.state.clips.filter((c) => c.provenance?.sourceId === "valorant-wiki" && JETT_URLS.has(c.provenance.sourceUrl ?? ""));

describe("agent voice-line panel", () => {
  test("opens from an agent card with focus on the heading; lines are grouped by wiki section", async () => {
    const h = await boot();
    await renderUi(
      <>
        <ExploreView />
        <DialogHost />
      </>,
    );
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

    const kills = group("Kills");
    const items = within(kills).getAllByRole("listitem");
    expect(items.length).toBe(3);
    expect(items[0]!.textContent).toContain("“Demo kill line one.”");
    expect(items[0]!.textContent).toContain("Kill / Multi-kill");
    // No transcript on the wiki: the fallback name, and takes are labelled.
    expect(within(group("Other lines")).getByText("Other lines – Jett Demo 1")).toBeTruthy();
    expect(within(group("Buy Phase")).getByText(/take 2/)).toBeTruthy();
    expect(within(panel()).getByRole("button", { name: "Add all 14" })).toBeTruthy();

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
    expect(within(panel()).getByRole("button", { name: "Add all 3" })).toBeTruthy();

    fireEvent.change(box, { target: { value: "spike defused" } });
    await settle();
    const rows = within(panel()).getAllByRole("listitem");
    expect(rows.length).toBe(1);
    expect(rows[0]!.textContent).toContain("Demo spike defused line.");

    fireEvent.change(box, { target: { value: "nothing like this" } });
    await settle();
    expect(screen.getByText("No lines match “nothing like this”.")).toBeTruthy();
  });

  test("preview fetches the bytes from the core and toggles to Stop", async () => {
    const h = await openPanel();
    const line = JETT_PAGE.lines.find((l) => l.section[0] === "Agent Selection")!;
    await actAsync(() => fireEvent.click(within(panel()).getByRole("button", { name: `Preview “${line.name}”` })));
    await settle();
    expect(h.calls("preview_voice_line")).toEqual([{ agentId: "jett", lineId: line.id }]);
    const stop = within(panel()).getByRole("button", { name: `Stop “${line.name}”` });
    expect(stop.getAttribute("aria-pressed")).toBe("true");
    await actAsync(() => fireEvent.click(stop));
    expect(within(panel()).getByRole("button", { name: `Preview “${line.name}”` })).toBeTruthy();
    expect(h.calls("preview_voice_line").length).toBe(1);
  });

  test("adding one line shows the personal-use notice once, then imports it with tags", async () => {
    const h = await openPanel();
    const [first, second] = JETT_PAGE.lines.filter((l) => l.section[0] === "Kills");
    await actAsync(() => fireEvent.click(within(panel()).getByRole("button", { name: `Add “${first!.name}”` })));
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
    expect(within(group("Kills")).getByLabelText(`Added: ${first!.name}`)).toBeTruthy();

    // The notice isn't asked again.
    await actAsync(() => fireEvent.click(within(panel()).getByRole("button", { name: `Add “${second!.name}”` })));
    await settle();
    expect(screen.queryByRole("dialog") === null).toBe(true);
    expect(newClips(h).length).toBe(2);
  });

  test("a section's Add all shows progress and marks every line Added", async () => {
    const h = await openPanel("jett", (h) => {
      h.mock.state.holdVoiceLines = true;
    });
    await actAsync(() => fireEvent.click(within(group("Kills")).getByRole("button", { name: "Add all 3 in Kills" })));
    await acceptNotice();
    await settle();

    expect(h.mock.state.heldVoiceLines).toBe(2); // two downloads at a time
    const bar = screen.getByRole("progressbar", { name: "Adding voice lines" });
    expect(bar.getAttribute("max")).toBe("3");
    expect(within(panel()).getByRole("status").textContent).toContain("0 of 3");
    // Other adds wait for the job.
    expect((within(panel()).getByRole("button", { name: "Add all 11" }) as HTMLButtonElement).disabled).toBe(true);

    await actAsync(() => h.mock.state.releaseVoiceLines());
    await settle();
    expect(screen.queryByRole("progressbar") === null).toBe(true);
    for (const l of JETT_PAGE.lines.filter((x) => x.section[0] === "Kills")) expect(within(group("Kills")).getByLabelText(`Added: ${l.name}`)).toBeTruthy();
    expect(newClips(h).length).toBe(3);
    expect(within(group("Kills")).getByRole("button", { name: "All of Kills added" })).toBeTruthy();
    expect(useToasts.getState().toasts.some((t) => t.level === "success" && t.message === "Added 3 Jett voice lines")).toBe(true);
  });

  test("Add all confirms the count; Cancel stops the job and adds nothing", async () => {
    const h = await openPanel("jett", (h) => {
      h.mock.state.holdVoiceLines = true;
    });
    await actAsync(() => fireEvent.click(within(panel()).getByRole("button", { name: "Add all 14" })));
    await acceptNotice();
    const dialog = screen.getByRole("dialog", { name: "Add all Jett voice lines?" });
    expect(dialog.textContent).toContain("about 14 voice lines");
    expect(dialog.textContent).toContain("two at a time");
    await confirm("Add all Jett voice lines?", "Add 14");
    await settle();
    expect(h.calls("import_voice_lines")[0]!.lineIds.length).toBe(14);
    expect(screen.getByRole("progressbar", { name: "Adding voice lines" })).toBeTruthy();

    await actAsync(() => fireEvent.click(within(panel()).getByRole("button", { name: "Cancel" })));
    await settle();
    expect(h.calls("cancel_voice_line_import").length).toBe(1);
    expect(screen.queryByRole("progressbar") === null).toBe(true);
    expect(newClips(h).length).toBe(0);
    expect(within(panel()).getByRole("button", { name: "Add all 14" })).toBeTruthy();
    expect(useToasts.getState().toasts.some((t) => t.message.startsWith("Stopped."))).toBe(true);
  });

  test("lines already in the library show Added and are skipped by Add all", async () => {
    const h = await boot();
    // Accepted before: no notice this time.
    await actAsync(() => useApp.getState().updateSettings((d) => void (d.ui.valorantLinesNoticeAccepted = true)));
    const selection = JETT_PAGE.lines.find((l) => l.section[0] === "Agent Selection")!;
    await h.mock.invoke("import_voice_lines", { agentId: "jett", lineIds: [selection.id] });
    expect(newClips(h).length).toBe(1);

    useUi.getState().openAgentVoiceLines("jett");
    await renderUi(
      <>
        <ExploreView />
        <DialogHost />
      </>,
    );
    await settle();
    expect(within(group("Agent Selection")).getByLabelText(`Added: ${selection.name}`)).toBeTruthy();
    expect(within(panel()).queryByRole("button", { name: `Add “${selection.name}”` }) === null).toBe(true);

    h.clearCalls();
    await actAsync(() => fireEvent.click(within(panel()).getByRole("button", { name: "Add all 13" })));
    await confirm("Add all Jett voice lines?", "Add 13");
    await settle();
    expect(h.calls("import_voice_lines")[0]!.lineIds).not.toContain(selection.id);
    expect(newClips(h).length).toBe(14);
    const all = within(panel()).getByRole("button", { name: "All added" }) as HTMLButtonElement;
    expect(all.disabled).toBe(true);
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
    await actAsync(() => fireEvent.click(within(panel()).getByRole("button", { name: /^Show \d+ in Library$/ })));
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
});
