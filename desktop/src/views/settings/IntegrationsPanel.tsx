/** Settings → Integrations: Freesound key, tool paths (yt-dlp, ffmpeg, whisper.cpp) and valorant-api.com. */
import type { ToolInfo } from "../../bindings";
import { Badge, CommitField, Section, Toggle } from "../../components/controls";
import { Icon } from "../../components/Icon";
import { openExternal, pickFile } from "../../lib/platform";
import { useApp } from "../../store/app";
import { useData } from "../../store/data";
import { run } from "../../store/run";
import { useSettingsSaver } from "./saver";

/** Where to request a Freesound API key. */
export const FREESOUND_APPLY_URL = "https://freesound.org/apiv2/apply";

type PathKey = "ytdlpPath" | "ffmpegPath" | "whisperCliPath" | "whisperModelPath";

const PATHS: { key: PathKey; label: string; tool: "ytdlp" | "ffmpeg" | "whisper" | null; extensions: string[]; placeholder: string }[] = [
  { key: "ytdlpPath", label: "yt-dlp", tool: "ytdlp", extensions: ["exe"], placeholder: "Automatic (Sounder's tools folder, then PATH)" },
  { key: "ffmpegPath", label: "ffmpeg", tool: "ffmpeg", extensions: ["exe"], placeholder: "Automatic (PATH)" },
  { key: "whisperCliPath", label: "whisper.cpp CLI (whisper-cli)", tool: "whisper", extensions: ["exe"], placeholder: "Not set — transcription off" },
  { key: "whisperModelPath", label: "Whisper model (ggml-*.bin)", tool: null, extensions: ["bin"], placeholder: "e.g. ggml-base.en.bin" },
];

function ToolBadge({ info }: { info: ToolInfo | undefined }) {
  if (!info) return null;
  return info.found ? <Badge tone="good">{info.version ? `Found v${info.version}` : "Found"}</Badge> : <Badge tone="warn">Not found</Badge>;
}

function PathRow({ row, value, info }: { row: (typeof PATHS)[number]; value: string | null; info: ToolInfo | undefined }) {
  const { save } = useSettingsSaver();
  const set = (v: string | null) => save((d) => void (d.integrations[row.key] = v));
  const browse = async () => {
    const path = await run(pickFile(`Choose ${row.label}`, row.extensions), { errorPrefix: "File dialog failed" });
    if (path) await set(path);
  };
  return (
    <div className="path-row">
      <CommitField label={row.label} value={value ?? ""} placeholder={row.placeholder} onCommit={(v) => set(v.trim() || null)} />
      <div className="path-actions">
        <ToolBadge info={info} />
        <button type="button" className="btn btn-sm" aria-label={`Browse for ${row.label}`} onClick={() => void browse()}>
          <Icon name="folder" size={14} /> Browse
        </button>
        {value && (
          <button type="button" className="link-btn" aria-label={`Reset ${row.label} path`} onClick={() => void set(null)}>
            Reset
          </button>
        )}
      </div>
    </div>
  );
}

/** Settings → Integrations: Freesound key, tool paths (yt-dlp, ffmpeg, whisper.cpp) and valorant-api.com. */
export function IntegrationsPanel() {
  const integrations = useApp((s) => s.state?.settings.integrations);
  const tools = useData((s) => s.tools);
  const installYtdlp = useData((s) => s.installYtdlp);
  const { save } = useSettingsSaver();
  if (!integrations) return null;
  return (
    <>
      <Section title="Freesound" description="Search and import Creative-Commons sounds from Explore. Attribution is stored with each clip.">
        <CommitField label="API key" type="password" value={integrations.freesoundApiKey ?? ""} placeholder="Paste your Freesound API key" onCommit={(v) => save((d) => void (d.integrations.freesoundApiKey = v.trim() || null))} />
        <button type="button" className="link-btn" onClick={() => void openExternal(FREESOUND_APPLY_URL)}>
          Get a free API key <Icon name="external" size={12} />
        </button>
      </Section>
      <Section
        title="Tools"
        description="Optional programs for link imports and transcription. Sounder can download yt-dlp for you."
        actions={
          tools?.ytdlp.installable && (
            <button type="button" className="btn btn-sm" onClick={() => void installYtdlp()}>
              <Icon name="download" size={14} /> {tools.ytdlp.found ? "Update yt-dlp" : "Install yt-dlp"}
            </button>
          )
        }
      >
        {PATHS.map((row) => (
          <PathRow key={row.key} row={row} value={integrations[row.key]} info={row.tool && tools ? tools[row.tool] : undefined} />
        ))}
      </Section>
      <Section title="VALORANT">
        <Toggle
          label="Fetch agent icons and abilities from valorant-api.com"
          checked={integrations.valorantApiEnabled}
          onChange={(v) => void save((d) => void (d.integrations.valorantApiEnabled = v))}
          hint="valorant-api.com is an unofficial community API, not affiliated with or endorsed by Riot Games. Off = the bundled agent list (no icons)."
        />
      </Section>
    </>
  );
}
