/** Settings → Interface & About: library layout, window behavior, setup wizard, updates and app info. */
import type { LibraryView } from "../../bindings";
import { Section, SelectField, Slider, Toggle } from "../../components/controls";
import { useApp } from "../../store/app";
import { confirmDialog } from "../../store/dialogs";
import { useSettingsSaver } from "./saver";
import { UpdatesSection } from "./UpdatesSection";

const LAYOUTS: { value: LibraryView; label: string }[] = [
  { value: "grid", label: "Grid of tiles" },
  { value: "list", label: "Compact list" },
];

/** Settings → Interface & About: library layout, window behavior, setup wizard and app info. */
export function UiPanel() {
  const ui = useApp((s) => s.state?.settings.ui);
  const state = useApp((s) => s.state);
  const { save, later } = useSettingsSaver();
  if (!ui || !state) return null;

  const rerunSetup = async () => {
    if (!(await confirmDialog({ title: "Run the setup wizard again?", message: "Your library, presets and hotkeys are kept.", confirmLabel: "Start setup" }))) return;
    await save((d) => void (d.ui.onboardingComplete = false));
  };

  return (
    <>
      <Section title="Interface">
        <SelectField<LibraryView> label="Library layout" value={ui.libraryView} options={LAYOUTS} onChange={(v) => void save((d) => void (d.ui.libraryView = v))} />
        <Slider label="Tile size" min={80} max={180} step={4} value={ui.tileSize} format={(v) => `${v} px`} onChange={(v) => later("tileSize", (d) => void (d.ui.tileSize = v))} />
        <Toggle label="Start minimized to the tray" checked={ui.startMinimized} onChange={(v) => void save((d) => void (d.ui.startMinimized = v))} />
        <Toggle label="Closing the window keeps Sounder running in the tray" checked={ui.closeToTray} onChange={(v) => void save((d) => void (d.ui.closeToTray = v))} hint="Hotkeys and the deck keep working while the window is hidden." />
        <button type="button" className="btn" onClick={() => void rerunSetup()}>
          Run setup again
        </button>
      </Section>
      <UpdatesSection />
      <Section title="About">
        <div className="kv small">
          <span>Version</span>
          <span>Sounder {state.version}</span>
          <span>Platform</span>
          <span>{state.platform}</span>
          <span>Data folder</span>
          <span className="mono" title={state.dataDir}>
            {state.dataDir}
          </span>
        </div>
        <p className="hint">
          Sounder processes your voice locally — nothing is uploaded. Imported audio stays on this PC and is never re-hosted. VALORANT is a trademark of Riot Games, Inc.; Sounder is not affiliated with or endorsed by Riot Games.
        </p>
      </Section>
    </>
  );
}
