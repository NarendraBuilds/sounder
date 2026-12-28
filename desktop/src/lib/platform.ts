/**
 * Thin wrappers over Tauri plugins (dialog, opener, webview drag & drop) with browser fallbacks,
 * so the UI behaves sensibly under `bun run dev` with the mock backend.
 */
import { isTauri } from "./api";

/** Audio file extensions accepted by the import dialog. */
export const AUDIO_EXTENSIONS = ["wav", "mp3", "ogg", "flac", "m4a", "aac", "opus", "webm"];

/** Fake folder used for browser-picked files (the mock only needs a path-like string). */
const BROWSER_DIR = "C:\\Users\\you\\Downloads";

/** Open a URL in the system browser. */
export async function openExternal(url: string): Promise<void> {
  if (isTauri()) {
    const { openUrl } = await import("@tauri-apps/plugin-opener");
    await openUrl(url);
    return;
  }
  window.open(url, "_blank", "noopener,noreferrer");
}

/** Browser fallback: let the user pick files with a hidden `<input type=file>`. Resolves with fake paths. */
function browserPick(accept: string, multiple: boolean): Promise<string[]> {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = accept;
    input.multiple = multiple;
    input.style.display = "none";
    input.addEventListener("change", () => {
      const names = Array.from(input.files ?? []).map((f) => `${BROWSER_DIR}\\${f.name}`);
      input.remove();
      resolve(names);
    });
    input.addEventListener("cancel", () => {
      input.remove();
      resolve([]);
    });
    document.body.appendChild(input);
    input.click();
  });
}

/** Pick one or more audio files to import. */
export async function pickAudioFiles(): Promise<string[]> {
  if (isTauri()) {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const res = await open({ multiple: true, directory: false, title: "Import sounds", filters: [{ name: "Audio", extensions: AUDIO_EXTENSIONS }] });
    if (res === null) return [];
    return Array.isArray(res) ? res : [res];
  }
  return browserPick(AUDIO_EXTENSIONS.map((e) => `.${e}`).join(","), true);
}

/** Pick a `.sounderpack` file to import. */
export async function pickPackFile(): Promise<string | null> {
  if (isTauri()) {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const res = await open({ multiple: false, directory: false, title: "Import sound pack", filters: [{ name: "Sounder pack", extensions: ["sounderpack"] }] });
    return typeof res === "string" ? res : null;
  }
  const picked = await browserPick(".sounderpack", false);
  return picked[0] ?? null;
}

/** Choose where to save an exported pack. */
export async function savePackPath(defaultName: string): Promise<string | null> {
  if (isTauri()) {
    const { save } = await import("@tauri-apps/plugin-dialog");
    return save({ title: "Export sound pack", defaultPath: defaultName, filters: [{ name: "Sounder pack", extensions: ["sounderpack"] }] });
  }
  return `C:\\Users\\you\\Documents\\${defaultName}`;
}

/** Pick any single file (tool paths, models). */
export async function pickFile(title: string, extensions: string[]): Promise<string | null> {
  if (isTauri()) {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const res = await open({ multiple: false, directory: false, title, filters: extensions.length ? [{ name: title, extensions }] : undefined });
    return typeof res === "string" ? res : null;
  }
  const picked = await browserPick(extensions.map((e) => `.${e}`).join(","), false);
  return picked[0] ?? null;
}

/** Callbacks for file drag & drop onto the window. */
export interface DropHandlers {
  onEnter(): void;
  onLeave(): void;
  onDrop(paths: string[]): void;
}

/**
 * Subscribe to files dragged onto the window: Tauri's native drag-drop events inside the app
 * (real paths), HTML5 drag events in a browser (file names only). Returns an unsubscribe function.
 */
export function onFileDrop(h: DropHandlers): () => void {
  if (isTauri()) {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    void import("@tauri-apps/api/webview").then(async ({ getCurrentWebview }) => {
      const un = await getCurrentWebview().onDragDropEvent((e) => {
        const p = e.payload;
        if (p.type === "enter") h.onEnter();
        else if (p.type === "leave") h.onLeave();
        else if (p.type === "drop") h.onDrop(p.paths);
      });
      if (cancelled) un();
      else unlisten = un;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }
  let depth = 0;
  const hasFiles = (e: DragEvent) => Array.from(e.dataTransfer?.types ?? []).includes("Files");
  const enter = (e: DragEvent) => {
    if (!hasFiles(e)) return;
    e.preventDefault();
    depth += 1;
    if (depth === 1) h.onEnter();
  };
  const over = (e: DragEvent) => {
    if (hasFiles(e)) e.preventDefault();
  };
  const leave = (e: DragEvent) => {
    if (!hasFiles(e)) return;
    depth = Math.max(0, depth - 1);
    if (depth === 0) h.onLeave();
  };
  const drop = (e: DragEvent) => {
    if (!hasFiles(e)) return;
    e.preventDefault();
    depth = 0;
    const names = Array.from(e.dataTransfer?.files ?? []).map((f) => `${BROWSER_DIR}\\${f.name}`);
    h.onLeave();
    if (names.length) h.onDrop(names);
  };
  window.addEventListener("dragenter", enter);
  window.addEventListener("dragover", over);
  window.addEventListener("dragleave", leave);
  window.addEventListener("drop", drop);
  return () => {
    window.removeEventListener("dragenter", enter);
    window.removeEventListener("dragover", over);
    window.removeEventListener("dragleave", leave);
    window.removeEventListener("drop", drop);
  };
}
