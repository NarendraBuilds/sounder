/** Settings → Interface & About → Updates: check GitHub for a new release and install it in place. */
import type { UpdateInfo, UpdateProgress } from "../../bindings";
import { Section, Toggle } from "../../components/controls";
import { useApp } from "../../store/app";
import { progressFraction, useUpdates } from "../../store/updates";
import { useSettingsSaver } from "./saver";

/** "12.3 MB" (decimal megabytes, like Windows Explorer's download dialogs). */
export function formatMegabytes(bytes: number): string {
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

/** Progress line under the bar. */
export function progressLabel(p: UpdateProgress | null): string {
  if (!p) return "Starting the download…";
  if (p.phase === "installing") return "Installing… Sounder will close and restart on its own.";
  return p.total ? `Downloading… ${formatMegabytes(p.downloaded)} of ${formatMegabytes(p.total)}` : `Downloading… ${formatMegabytes(p.downloaded)}`;
}

function releaseDate(date: string | null): string | null {
  if (!date) return null;
  const d = new Date(date);
  return Number.isNaN(d.getTime()) ? null : d.toLocaleDateString(undefined, { year: "numeric", month: "long", day: "numeric" });
}

function Release({ update }: { update: UpdateInfo }) {
  const published = releaseDate(update.date);
  return (
    <div className="update-release">
      <p>
        <strong>Sounder {update.version} is available.</strong> You have {update.currentVersion}
        {published ? `. Released ${published}.` : "."}
      </p>
      {update.notes && (
        <div className="update-notes" tabIndex={0} aria-label="Release notes">
          {update.notes}
        </div>
      )}
    </div>
  );
}

function InstallProgress({ progress }: { progress: UpdateProgress | null }) {
  const fraction = progressFraction(progress);
  return (
    <div className="import-progress" aria-live="polite">
      <progress max={1} value={fraction ?? undefined} aria-label="Update progress" />
      <span className="small muted">{progressLabel(progress)}</span>
    </div>
  );
}

/** Check for updates, show what's new, install with progress, and the startup-check toggle. */
export function UpdatesSection() {
  const version = useApp((s) => s.state?.version ?? "");
  const auto = useApp((s) => s.state?.settings.ui.checkForUpdates ?? true);
  const { status, update, progress, error, check, install } = useUpdates();
  const { save } = useSettingsSaver();
  const busy = status === "checking" || status === "installing";

  return (
    <Section title="Updates">
      {status === "upToDate" && <p role="status">You're on the latest version ({version}).</p>}
      {status === "checking" && <p role="status">Checking for updates…</p>}
      {update && (status === "available" || status === "installing") && <Release update={update} />}
      {status === "installing" && <InstallProgress progress={progress} />}
      {error && (
        <p className="field-error" role="alert">
          {error}
        </p>
      )}
      <div className="update-actions">
        {update && status !== "installing" && (
          <button type="button" className="btn btn-primary" onClick={() => void install()}>
            Install and restart
          </button>
        )}
        <button type="button" className="btn" disabled={busy} onClick={() => void check()}>
          Check for updates
        </button>
      </div>
      <Toggle
        label="Check for updates when Sounder starts"
        checked={auto}
        onChange={(v) => void save((d) => void (d.ui.checkForUpdates = v))}
        hint="Asks GitHub for the latest release; nothing is downloaded until you choose Install. Updates are signed, and Sounder refuses any that aren't."
      />
    </Section>
  );
}
