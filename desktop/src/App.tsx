/** App root: boots the stores, then shows onboarding or the main window (PRD §12.1). */
import { useEffect, useState } from "react";
import { DialogHost } from "./components/DialogHost";
import { Toasts } from "./components/Toasts";
import { NAV_ITEMS, Nav } from "./shell/Nav";
import { NowPlaying } from "./shell/NowPlaying";
import { TopBar } from "./shell/TopBar";
import { useApp } from "./store/app";
import { loadInitial, subscribeAll } from "./store/events";
import { useUi, type View } from "./store/ui";
import { scheduleStartupUpdateCheck } from "./store/updates";
import { DeckView } from "./views/deck/DeckView";
import { ClipEditor } from "./views/editor/ClipEditor";
import { ExploreView } from "./views/explore/ExploreView";
import { ImportUrlDialog } from "./views/explore/ImportUrlDialog";
import { HotkeysView } from "./views/hotkeys/HotkeysView";
import { LibraryView } from "./views/library/LibraryView";
import { Onboarding } from "./views/onboarding/Onboarding";
import { SettingsView } from "./views/settings/SettingsView";
import { VoiceView } from "./views/voice/VoiceView";

/** Ctrl+1…6 → view (ignored while typing). */
export function viewForShortcut(e: Pick<KeyboardEvent, "ctrlKey" | "metaKey" | "altKey" | "shiftKey" | "key">): View | null {
  if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return null;
  const n = Number(e.key);
  return Number.isInteger(n) && n >= 1 && n <= NAV_ITEMS.length ? NAV_ITEMS[n - 1]!.view : null;
}

function CurrentView({ view }: { view: View }) {
  switch (view) {
    case "library":
      return <LibraryView />;
    case "voice":
      return <VoiceView />;
    case "hotkeys":
      return <HotkeysView />;
    case "deck":
      return <DeckView />;
    case "explore":
      return <ExploreView />;
    case "settings":
      return <SettingsView />;
  }
}

/** Main window: nav rail, top bar, current view, now-playing bar and overlays. */
export function Shell() {
  const view = useUi((s) => s.view);
  const importUrl = useUi((s) => s.importUrl);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const next = viewForShortcut(e);
      if (!next) return;
      e.preventDefault();
      useUi.getState().setView(next);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  // Once the main window is up (not during first-run setup), look for a new release.
  useEffect(() => scheduleStartupUpdateCheck(), []);
  return (
    <div className="app">
      <Nav />
      <div className="app-main">
        <TopBar />
        <main className="content" id="main">
          <CurrentView view={view} />
        </main>
        <NowPlaying />
      </div>
      <ClipEditor />
      {importUrl && <ImportUrlDialog key={importUrl} url={importUrl} />}
    </div>
  );
}

/** Loading / fatal-error screen. */
function Splash({ error, onRetry }: { error: string | null; onRetry(): void }) {
  return (
    <main className="splash">
      <img src="/logo.svg" alt="" width={56} height={56} />
      {error ? (
        <>
          <h1>Sounder couldn't start</h1>
          <p className="field-error" role="alert">
            {error}
          </p>
          <button type="button" className="btn btn-primary" onClick={onRetry}>
            Try again
          </button>
        </>
      ) : (
        <p aria-live="polite">Starting Sounder…</p>
      )}
    </main>
  );
}

/** Root component: splash while loading, the onboarding wizard on first run, else the main shell; plus toasts and dialogs. */
export function App() {
  const ready = useApp((s) => s.state !== null);
  const loadError = useApp((s) => s.loadError);
  const onboarded = useApp((s) => s.state?.settings.ui.onboardingComplete ?? false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let off: (() => void) | null = null;
    let live = true;
    void subscribeAll().then((unsub) => {
      if (live) off = unsub;
      else unsub();
    });
    void loadInitial();
    return () => {
      live = false;
      off?.();
    };
  }, [attempt]);

  return (
    <>
      {!ready ? <Splash error={loadError} onRetry={() => setAttempt((a) => a + 1)} /> : onboarded ? <Shell /> : <Onboarding />}
      <Toasts />
      <DialogHost />
    </>
  );
}
