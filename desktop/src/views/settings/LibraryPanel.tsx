/** Settings → Library: loudness target, content visibility, import behavior, cache and packs. */
import { useState } from "react";
import { Section, Slider, Toggle } from "../../components/controls";
import { Icon } from "../../components/Icon";
import { api } from "../../lib/api";
import { emptyQuery } from "../../lib/facets";
import { useApp } from "../../store/app";
import { confirmDialog } from "../../store/dialogs";
import { run } from "../../store/run";
import { exportPack, importPackFromDialog } from "../library/importer";
import { useSettingsSaver } from "./saver";

/** Every clip id in the library (hidden content included). */
export async function allClipIds(): Promise<string[]> {
  const page = await api.queryClips({ ...emptyQuery(), sort: "name", limit: null, visibility: { showExplicit: true, showEarRape: true, hideMisleading: false } });
  return page.clips.map((c) => c.id);
}

/** Settings → Library: loudness target, content visibility, import behavior, cache and packs. */
export function LibraryPanel() {
  const lib = useApp((s) => s.state?.settings.library);
  const { save, later } = useSettingsSaver();
  const [exporting, setExporting] = useState(false);
  if (!lib) return null;

  const setEarRape = async (v: boolean) => {
    if (v && !(await confirmDialog({ title: "Show ear-rape clips?", message: "These clips are distorted and extremely loud. The limiter still protects your teammates, but they will be unpleasant.", confirmLabel: "Show them" }))) return;
    await save((d) => void (d.library.showEarRape = v));
  };

  const exportAll = async () => {
    setExporting(true);
    const ids = await run(allClipIds(), { errorPrefix: "Couldn't list clips" });
    if (ids) await exportPack(ids, "sounder-library.sounderpack");
    setExporting(false);
  };

  return (
    <>
      <Section title="Loudness">
        <Slider label="Target loudness" min={-30} max={-8} step={1} value={lib.targetLufs} format={(v) => `${v} LUFS`} onChange={(v) => later("targetLufs", (d) => void (d.library.targetLufs = v))} hint="Clips are normalized to this level so nothing blasts out of nowhere. −16 LUFS suits most games." />
        <Toggle label="Trim silence when importing" checked={lib.autoTrimSilence} onChange={(v) => void save((d) => void (d.library.autoTrimSilence = v))} />
      </Section>
      <Section title="Content" description="Hidden clips stay in your library; they just don't show or play.">
        <Toggle label="Show explicit clips" checked={lib.showExplicit} onChange={(v) => void save((d) => void (d.library.showExplicit = v))} />
        <Toggle label="Show ear-rape clips" checked={lib.showEarRape} onChange={(v) => void setEarRape(v)} />
        <Toggle label="Show misleading callouts in competitive games" checked={lib.showMisleadingInCompetitive} onChange={(v) => void save((d) => void (d.library.showMisleadingInCompetitive = v))} hint="Fake callouts (e.g. a wrong site call) are hidden in competitive profiles by default." />
      </Section>
      <Section title="Storage">
        <Slider label="Decoded audio cache" min={64} max={2048} step={64} value={lib.audioCacheMb} format={(v) => `${v} MiB`} onChange={(v) => later("audioCacheMb", (d) => void (d.library.audioCacheMb = v))} hint="Keeps recently played clips decoded in memory for instant playback." />
        <div className="row">
          <button type="button" className="btn" onClick={() => void importPackFromDialog()}>
            <Icon name="upload" size={16} /> Import pack…
          </button>
          <button type="button" className="btn" disabled={exporting} onClick={() => void exportAll()}>
            <Icon name="download" size={16} /> {exporting ? "Exporting…" : "Export library as pack…"}
          </button>
        </div>
      </Section>
    </>
  );
}
