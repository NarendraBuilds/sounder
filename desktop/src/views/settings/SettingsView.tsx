/** Settings view: Audio, Library, Profiles, Integrations, Interface & About (tab from `useUi.settingsTab`). */
import type { KeyboardEvent } from "react";
import { useApp } from "../../store/app";
import { useUi, type SettingsTab } from "../../store/ui";
import { AudioPanel } from "./AudioPanel";
import { IntegrationsPanel } from "./IntegrationsPanel";
import { LibraryPanel } from "./LibraryPanel";
import { ProfilesPanel } from "./ProfilesPanel";
import { UiPanel } from "./UiPanel";

/** Tabs in display order. */
export const SETTINGS_TABS: { id: SettingsTab; label: string }[] = [
  { id: "audio", label: "Audio" },
  { id: "library", label: "Library" },
  { id: "profiles", label: "Profiles" },
  { id: "integrations", label: "Integrations" },
  { id: "ui", label: "Interface & About" },
];

/** Settings view: vertical tabs and the selected panel. */
export function SettingsView() {
  const tab = useUi((s) => s.settingsTab);
  const open = useUi((s) => s.openSettings);
  const saving = useApp((s) => s.saving);

  const onKey = (e: KeyboardEvent, i: number) => {
    const dir = e.key === "ArrowDown" || e.key === "ArrowRight" ? 1 : e.key === "ArrowUp" || e.key === "ArrowLeft" ? -1 : 0;
    if (!dir) return;
    e.preventDefault();
    const next = SETTINGS_TABS[(i + dir + SETTINGS_TABS.length) % SETTINGS_TABS.length]!;
    open(next.id);
    document.getElementById(`settings-tab-${next.id}`)?.focus();
  };

  return (
    <div className="view settings-view">
      <header className="view-head">
        <h1>Settings</h1>
        <span className="hint" aria-live="polite">
          {saving ? "Saving…" : "Changes save automatically"}
        </span>
      </header>
      <div className="settings-layout">
        <div className="settings-tabs" role="tablist" aria-orientation="vertical" aria-label="Settings sections">
          {SETTINGS_TABS.map((t, i) => (
            <button
              key={t.id}
              id={`settings-tab-${t.id}`}
              type="button"
              role="tab"
              aria-selected={tab === t.id}
              aria-controls="settings-panel"
              tabIndex={tab === t.id ? 0 : -1}
              onClick={() => open(t.id)}
              onKeyDown={(e) => onKey(e, i)}
            >
              {t.label}
            </button>
          ))}
        </div>
        <div id="settings-panel" role="tabpanel" aria-labelledby={`settings-tab-${tab}`} className="settings-panel">
          {tab === "audio" && <AudioPanel />}
          {tab === "library" && <LibraryPanel />}
          {tab === "profiles" && <ProfilesPanel />}
          {tab === "integrations" && <IntegrationsPanel />}
          {tab === "ui" && <UiPanel />}
        </div>
      </div>
    </div>
  );
}
