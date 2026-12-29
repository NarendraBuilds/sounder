/** Reset every store to its initial data (tests; also used when the backend is swapped). */
import { emptyQuery } from "../lib/facets";
import { bundledAgents } from "../lib/valorant";
import { initialApp, useApp } from "./app";
import { useClipCache } from "./clips";
import { initialData, useData } from "./data";
import { useDialogs } from "./dialogs";
import { initialExplore, useExplore } from "./explore";
import { initialLibrary, useLibrary } from "./library";
import { useImports, useMeters, usePlayback } from "./live";
import { resetToasts } from "./toasts";
import { initialUi, useUi } from "./ui";
import { initialUpdates, useUpdates } from "./updates";
import { initialVoiceLineImports, useVoiceLineImports } from "./voiceLines";

/** Reset every store to its initial state (tests). */
export function resetAllStores(): void {
  useApp.setState({ ...initialApp });
  useData.setState({ ...initialData, agents: bundledAgents() });
  useLibrary.setState({ ...initialLibrary, query: emptyQuery() });
  useUi.setState({ ...initialUi });
  useMeters.setState({ meters: null });
  usePlayback.setState({ voices: {}, queued: [] });
  useImports.setState({ progress: {} });
  useDialogs.getState().request?.resolve(null);
  useDialogs.setState({ request: null });
  useClipCache.setState({ byId: {} });
  useExplore.setState({ ...initialExplore });
  useUpdates.setState({ ...initialUpdates });
  useVoiceLineImports.setState({ ...initialVoiceLineImports });
  resetToasts();
}
