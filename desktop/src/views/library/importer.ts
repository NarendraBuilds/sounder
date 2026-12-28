/** Import local files / packs and summarize the results as toasts. */
import type { ImportResult } from "../../bindings";
import { api } from "../../lib/api";
import { defaultImportOptions } from "../../lib/defaults";
import { plural } from "../../lib/format";
import { pickAudioFiles, pickPackFile, savePackPath } from "../../lib/platform";
import { useApp } from "../../store/app";
import { run } from "../../store/run";
import { toast } from "../../store/toasts";

const PACK_RE = /\.sounderpack$/i;

/** File name of a path (either separator). */
export function baseName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

/** Toast a summary of import results (one success toast, one per failure, warnings collapsed). */
export function reportImport(results: readonly ImportResult[]): void {
  const ok = results.filter((r) => r.clip);
  const failed = results.filter((r) => !r.clip);
  if (ok.length === 1) toast("success", `Imported “${ok[0]!.clip!.name}”`);
  else if (ok.length > 1) toast("success", `Imported ${plural(ok.length, "clip")}`);
  for (const r of failed) toast("error", `${baseName(r.input)}: ${r.error ?? "import failed"}`);
  const warnings = ok.flatMap((r) => r.warnings.map((w) => `${r.clip!.name}: ${w}`));
  if (warnings.length === 1) toast("info", warnings[0]!);
  else if (warnings.length > 1) toast("info", `${plural(warnings.length, "import note")}: ${warnings.slice(0, 2).join("; ")}${warnings.length > 2 ? "…" : ""}`);
}

/** Import dropped/picked paths: `.sounderpack` files as packs, the rest as audio. */
export async function importPaths(paths: readonly string[]): Promise<ImportResult[]> {
  const packs = paths.filter((p) => PACK_RE.test(p));
  const files = paths.filter((p) => !PACK_RE.test(p));
  const results: ImportResult[] = [];
  if (files.length) {
    const trim = useApp.getState().state?.settings.library.autoTrimSilence ?? true;
    const r = await run(api.importFiles(files, defaultImportOptions({ trimSilence: trim })), { errorPrefix: "Import failed" });
    if (r) results.push(...r);
  }
  for (const pack of packs) {
    const r = await run(api.importPack(pack), { errorPrefix: `Couldn't import ${baseName(pack)}` });
    if (r) results.push(...r);
  }
  reportImport(results);
  return results;
}

/** File dialog → import audio files. */
export async function importFromDialog(): Promise<void> {
  const paths = await run(pickAudioFiles(), { errorPrefix: "File dialog failed" });
  if (paths && paths.length) await importPaths(paths);
}

/** File dialog → import a pack. */
export async function importPackFromDialog(): Promise<void> {
  const path = await run(pickPackFile(), { errorPrefix: "File dialog failed" });
  if (path) await importPaths([path]);
}

/** Save dialog → export the given clips as a pack. */
export async function exportPack(clipIds: readonly string[], suggestedName = "sounder-pack.sounderpack"): Promise<void> {
  if (clipIds.length === 0) return;
  const path = await run(savePackPath(suggestedName), { errorPrefix: "Save dialog failed" });
  if (!path) return;
  await run(api.exportPack([...clipIds], path), { success: `Exported ${plural(clipIds.length, "clip")} to ${baseName(path)}`, errorPrefix: "Export failed" });
}
