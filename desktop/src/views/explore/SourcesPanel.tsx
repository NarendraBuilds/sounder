/** Source registry (how each site is integrated, license, ToS) and external tool status. */
import { useState, type ReactNode } from "react";
import type { SourceInfo, ToolInfo } from "../../bindings";
import { Badge, Section } from "../../components/controls";
import { Icon } from "../../components/Icon";
import { INTEGRATION_MODE_LABELS, LICENSE_LABELS } from "../../lib/labels";
import { openExternal } from "../../lib/platform";
import { useData } from "../../store/data";
import { useUi } from "../../store/ui";

const MODE_TONE: Record<SourceInfo["mode"], "good" | "accent" | "neutral" | "bad"> = { api: "good", urlImport: "accent", reference: "neutral", unsupported: "bad" };

/** Source registry list. */
export function SourcesList({ sources }: { sources: readonly SourceInfo[] }) {
  return (
    <ul className="sources" aria-label="Sources">
      {sources.map((s) => (
        <li key={s.id} className={`source card${s.enabled ? "" : " disabled"}`}>
          <div className="source-main">
            <span className="source-name">{s.name}</span>
            <span className="hint">{s.description}</span>
            {s.notes && <span className="hint">{s.notes}</span>}
          </div>
          <div className="chips small">
            <Badge tone={MODE_TONE[s.mode]}>{INTEGRATION_MODE_LABELS[s.mode]}</Badge>
            <Badge>{LICENSE_LABELS[s.license]}</Badge>
            {!s.enabled && <Badge tone="bad">Disabled</Badge>}
          </div>
          <div className="source-actions">
            <button type="button" className="link-btn" aria-label={`Open ${s.name}`} onClick={() => void openExternal(s.url)}>
              Visit <Icon name="external" size={12} />
            </button>
            {s.tosUrl && (
              <button type="button" className="link-btn" aria-label={`${s.name} terms of service`} onClick={() => void openExternal(s.tosUrl!)}>
                Terms
              </button>
            )}
            <span className="hint">verified {s.verifiedAt}</span>
          </div>
        </li>
      ))}
    </ul>
  );
}

function ToolRow({ name, purpose, info, action }: { name: string; purpose: string; info: ToolInfo; action?: ReactNode }) {
  return (
    <li className="tool">
      <div className="tool-main">
        <span className="tool-name">{name}</span>
        <span className="hint">{purpose}</span>
        {info.path && (
          <span className="mono small" title={info.path}>
            {info.path}
          </span>
        )}
      </div>
      {info.found ? <Badge tone="good">{info.version ? `v${info.version}` : "Found"}</Badge> : <Badge tone="warn">Not found</Badge>}
      {action}
    </li>
  );
}

/** yt-dlp / ffmpeg / whisper status with install/update for yt-dlp. */
export function ToolsPanel() {
  const tools = useData((s) => s.tools);
  const install = useData((s) => s.installYtdlp);
  const loadTools = useData((s) => s.loadTools);
  const openSettings = useUi((s) => s.openSettings);
  return (
    <Section
      title="Tools"
      description="Optional helpers for link imports and transcription."
      actions={
        <>
          <button type="button" className="btn btn-sm" onClick={() => void loadTools()}>
            <Icon name="refresh" size={14} /> Re-check
          </button>
          <button type="button" className="btn btn-sm" onClick={() => openSettings("integrations")}>
            Paths…
          </button>
        </>
      }
    >
      {!tools ? (
        <p className="hint">Checking tools…</p>
      ) : (
        <ul className="tools" aria-label="Tools">
          <ToolRow
            name="yt-dlp"
            purpose="Extracts audio from YouTube / TikTok / Instagram links."
            info={tools.ytdlp}
            action={
              tools.ytdlp.installable && (
                <InstallButton found={tools.ytdlp.found} onInstall={install} />
              )
            }
          />
          <ToolRow name="ffmpeg" purpose="Decodes formats yt-dlp downloads." info={tools.ffmpeg} />
          <ToolRow name="whisper.cpp" purpose="Optional on-device transcription (searchable callouts)." info={tools.whisper} />
        </ul>
      )}
    </Section>
  );
}

function InstallButton({ found, onInstall }: { found: boolean; onInstall(): Promise<void> }) {
  const [busy, setBusy] = useState(false);
  return (
    <button
      type="button"
      className="btn btn-sm"
      disabled={busy}
      onClick={async () => {
        setBusy(true);
        await onInstall();
        setBusy(false);
      }}
    >
      {busy ? "Installing…" : found ? "Update" : "Install"}
    </button>
  );
}
