/**
 * URL import confirmation (PRD FR-7.3): `inspect_url` → rights notice + editable name/tags →
 * `import_url` with live `app://import-progress`.
 */
import { useEffect, useState } from "react";
import type { ImportProgress, ImportStage, UrlInspection } from "../../bindings";
import { Badge, TextField } from "../../components/controls";
import { Icon } from "../../components/Icon";
import { Modal } from "../../components/overlay";
import { api } from "../../lib/api";
import { defaultImportOptions } from "../../lib/defaults";
import { LICENSE_LABELS, URL_METHOD_LABELS } from "../../lib/labels";
import { useApp } from "../../store/app";
import { useData } from "../../store/data";
import { findSource, useExplore } from "../../store/explore";
import { useLibrary } from "../../store/library";
import { useImports } from "../../store/live";
import { errorText, run } from "../../store/run";
import { useUi } from "../../store/ui";
import { TagEditor, type Tags } from "../editor/TagEditor";
import { reportImport } from "../library/importer";

/** Progress stage labels. */
export const STAGE_LABELS: Record<ImportStage, string> = {
  resolving: "Resolving link…",
  downloading: "Downloading…",
  decoding: "Decoding…",
  analyzing: "Analyzing loudness…",
  transcribing: "Transcribing…",
  done: "Done",
  failed: "Failed",
};

/** Progress bar + message for one import. */
export function ImportProgressBar({ progress }: { progress: ImportProgress }) {
  const label = progress.message ? `${STAGE_LABELS[progress.stage]} ${progress.message}` : STAGE_LABELS[progress.stage];
  return (
    <div className={`import-progress${progress.stage === "failed" ? " failed" : ""}`} aria-live="polite">
      <progress max={1} value={progress.fraction ?? undefined} aria-label="Import progress" />
      <span className="hint">{label}</span>
    </div>
  );
}

type Inspect = { status: "loading" } | { status: "error"; message: string } | { status: "ready"; inspection: UrlInspection };

/** Props for {@link ImportUrlDialog}. */
export interface ImportUrlDialogProps {
  url: string;
}

/** Inspect a URL, confirm name/license/tags and import it with progress. */
export function ImportUrlDialog({ url }: ImportUrlDialogProps) {
  const [inspect, setInspect] = useState<Inspect>({ status: "loading" });
  const [attempt, setAttempt] = useState(0);
  const [name, setName] = useState("");
  const [tags, setTags] = useState<Tags>({});
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const progress = useImports((s) => s.progress[url]);
  const tools = useData((s) => s.tools);
  const sources = useExplore((s) => s.feed?.sources);
  const taxonomy = useLibrary((s) => s.taxonomy);
  const autoTrim = useApp((s) => s.state?.settings.library.autoTrimSilence ?? true);

  useEffect(() => {
    let live = true;
    setInspect({ status: "loading" });
    api.inspectUrl(url).then(
      (inspection) => {
        if (!live) return;
        setInspect({ status: "ready", inspection });
        setName((n) => n || inspection.title || "");
        setTags((t) => (Object.keys(t).length ? t : inspection.suggestedTags));
      },
      (e: unknown) => live && setInspect({ status: "error", message: errorText(e) }),
    );
    return () => {
      live = false;
    };
  }, [url, attempt]);

  const close = () => {
    if (!busy) useImports.getState().clear(url);
    useUi.getState().openImport(null);
  };

  const inspection = inspect.status === "ready" ? inspect.inspection : null;
  const source = inspection ? findSource(sources, inspection.sourceId) : undefined;
  const license = source?.license ?? "personalUse";
  const blocked = inspection ? inspection.blockedReason ?? (inspection.method === "unsupported" ? "This link can't be imported." : null) : null;
  const canInstallYtdlp = inspection?.method === "ytDlp" && tools !== null && !tools.ytdlp.found && tools.ytdlp.installable;

  const installYtdlp = async () => {
    setBusy(true);
    await useData.getState().installYtdlp();
    setBusy(false);
    setAttempt((a) => a + 1);
  };

  const doImport = async () => {
    if (!inspection || blocked) return;
    setBusy(true);
    setFailure(null);
    const options = defaultImportOptions({ name: name.trim() || null, tags, trimSilence: autoTrim, sourceId: inspection.sourceId, sourceUrl: url, license });
    const result = await run(api.importUrl(url, options), { errorPrefix: "Import failed" });
    setBusy(false);
    if (!result) return;
    if (result.clip) {
      reportImport([result]);
      useImports.getState().clear(url);
      useUi.getState().openImport(null);
    } else {
      setFailure(result.error ?? "Import failed");
    }
  };

  return (
    <Modal
      wide
      title="Import from link"
      onClose={close}
      footer={
        <>
          <span className="spacer" />
          <button type="button" className="btn" onClick={close}>
            {busy ? "Hide" : "Cancel"}
          </button>
          <button type="button" className="btn btn-primary" disabled={!inspection || Boolean(blocked) || busy} onClick={() => void doImport()}>
            <Icon name="download" size={16} /> {busy ? "Importing…" : failure ? "Try again" : "Import"}
          </button>
        </>
      }
    >
      <p className="mono url-line" title={url}>
        {url}
      </p>
      {inspect.status === "loading" && (
        <p className="hint" aria-live="polite">
          Checking the link…
        </p>
      )}
      {inspect.status === "error" && (
        <div className="callout bad" role="alert">
          <Icon name="alert" size={16} /> {inspect.message}
          <button type="button" className="link-btn" onClick={() => setAttempt((a) => a + 1)}>
            Retry
          </button>
        </div>
      )}
      {inspection && (
        <>
          <div className="inspect-meta">
            <Badge tone="accent">{source?.name ?? inspection.sourceId}</Badge>
            <Badge>{URL_METHOD_LABELS[inspection.method]}</Badge>
            <Badge tone={license === "personalUse" ? "warn" : "good"}>{LICENSE_LABELS[license]}</Badge>
          </div>
          {blocked && (
            <div className="callout bad" role="alert">
              <Icon name="alert" size={16} /> {blocked}
              {canInstallYtdlp && (
                <button type="button" className="btn btn-sm" disabled={busy} onClick={() => void installYtdlp()}>
                  Install yt-dlp
                </button>
              )}
            </div>
          )}
          <p className="callout warn rights" role="note">
            <Icon name="info" size={16} /> {inspection.rightsNotice}
          </p>
          <TextField label="Name" value={name} onChange={setName} placeholder={inspection.title ?? "Clip name"} maxLength={120} />
          {taxonomy.length > 0 && <TagEditor taxonomy={taxonomy} tags={tags} onChange={setTags} />}
        </>
      )}
      {progress && <ImportProgressBar progress={progress} />}
      {failure && (
        <p className="field-error" role="alert">
          {failure}
        </p>
      )}
    </Modal>
  );
}
