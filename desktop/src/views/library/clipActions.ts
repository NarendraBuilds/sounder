/** Clip actions shared by the tile context menu, list rows and the bulk bar. */
import type { Clip, Collection, Facet, Hotkey } from "../../bindings";
import type { MenuItem } from "../../components/ContextMenu";
import { formatAccelerator, formatTrigger } from "../../lib/accelerator";
import { api } from "../../lib/api";
import { emptyPatch } from "../../lib/defaults";
import { plural, slugify } from "../../lib/format";
import { hotkeyClipIds, newHotkey } from "../../lib/macro";
import { playClip, previewClip } from "../../store/actions";
import { useData } from "../../store/data";
import { confirmDialog } from "../../store/dialogs";
import { useLibrary } from "../../store/library";
import { run } from "../../store/run";
import { toast } from "../../store/toasts";
import { useUi } from "../../store/ui";
import { createManualCollection } from "./CollectionsPanel";
import { exportPack } from "./importer";

/** Delete clips after confirmation. Resolves `true` when deleted. */
export async function deleteClips(clips: readonly Pick<Clip, "id" | "name">[]): Promise<boolean> {
  if (clips.length === 0) return false;
  const title = clips.length === 1 ? `Delete “${clips[0]!.name}”?` : `Delete ${plural(clips.length, "clip")}?`;
  const ok = await confirmDialog({ title, message: "This removes the audio file and its hotkeys/deck tiles. It can't be undone.", confirmLabel: "Delete", danger: true });
  if (!ok) return false;
  const res = await run(api.deleteClips(clips.map((c) => c.id)), { success: clips.length === 1 ? "Clip deleted" : `${plural(clips.length, "clip")} deleted`, errorPrefix: "Delete failed" });
  if (res === undefined) return false;
  const lib = useLibrary.getState();
  if (lib.editingId && clips.some((c) => c.id === lib.editingId)) lib.openEditor(null);
  lib.clearSelection();
  return true;
}

/** Add clips to a collection (or create one first when `collectionId` is `null`). */
export async function addToCollection(collectionId: string | null, clipIds: string[]): Promise<void> {
  if (clipIds.length === 0) return;
  if (collectionId === null) {
    await createManualCollection(clipIds);
    return;
  }
  const col = await run(api.addToCollection(collectionId, clipIds), { errorPrefix: "Couldn't add to collection" });
  if (!col) return;
  toast("success", `Added ${plural(clipIds.length, "clip")} to “${col.name}”`);
  await Promise.all([useData.getState().loadCollections(), useLibrary.getState().refresh()]);
}

/** Merge tag values into each clip's stored tags (bulk tagging). */
export async function addTags(clips: readonly Clip[], facet: Facet, values: readonly string[]): Promise<void> {
  const clean = [...new Set(values.map((v) => (facet === "custom" ? slugify(v) : v)).filter(Boolean))];
  if (clean.length === 0 || clips.length === 0) return;
  const results = await Promise.all(
    clips.map((c) => {
      const tags = { [facet]: [...new Set([...(c.tags[facet] ?? []), ...clean])] };
      return run(api.updateClip(c.id, { ...emptyPatch(), tags }), { errorPrefix: `Couldn't tag ${c.name}` });
    }),
  );
  const ok = results.filter(Boolean).length;
  if (ok) toast("success", `Tagged ${plural(ok, "clip")}`);
}

/** Toggle a clip's favorite flag. */
export async function toggleFavorite(clipId: string): Promise<void> {
  await run(api.toggleFavorite(clipId), { errorPrefix: "Couldn't update favorite" });
}

/** First enabled hotkey that plays `clipId`, preferring global and active-profile bindings. */
export function hotkeyForClip(hotkeys: readonly Hotkey[], clipId: string, profileId?: string | null): Hotkey | undefined {
  const matches = hotkeys.filter((h) => hotkeyClipIds(h).includes(clipId));
  return (
    matches.find((h) => h.enabled && (h.profileId === null || h.profileId === profileId)) ?? matches.find((h) => h.enabled) ?? matches[0]
  );
}

/** clip id → short hotkey label for tiles. */
export function hotkeyLabels(hotkeys: readonly Hotkey[], profileId?: string | null): Map<string, string> {
  const out = new Map<string, string>();
  const ordered = [...hotkeys].filter((h) => h.enabled).sort((a, b) => Number(a.profileId !== null && a.profileId !== profileId) - Number(b.profileId !== null && b.profileId !== profileId));
  for (const h of ordered) {
    for (const id of hotkeyClipIds(h)) if (!out.has(id)) out.set(id, h.trigger.type === "shortcut" ? formatAccelerator(h.trigger.accelerator) : formatTrigger(h.trigger));
  }
  return out;
}

/** Context-menu entries for one clip. */
export function clipMenuItems(clip: Clip, ctx: { collections: readonly Collection[]; currentCollectionId: string | null; hotkey: Hotkey | undefined }): (MenuItem | "separator")[] {
  const manual = ctx.collections.filter((c) => c.kind.type === "manual");
  const current = ctx.collections.find((c) => c.id === ctx.currentCollectionId);
  const inCurrent = current?.kind.type === "manual" && current.kind.clipIds.includes(clip.id);
  const items: (MenuItem | "separator")[] = [
    { label: "Play", hint: "through mic", onSelect: () => void playClip(clip.id, clip.name) },
    { label: "Preview", hint: "only you hear it", onSelect: () => void previewClip(clip.id) },
    { label: "Edit…", hint: "F2", onSelect: () => useLibrary.getState().openEditor(clip.id) },
    { label: clip.isFavorite ? "Remove from favorites" : "Add to favorites", hint: "F", onSelect: () => void toggleFavorite(clip.id) },
    "separator",
    {
      label: "Add to collection",
      children: [
        ...manual.map((c) => ({
          label: `${c.emoji} ${c.name}`,
          disabled: c.kind.type === "manual" && c.kind.clipIds.includes(clip.id),
          onSelect: () => void addToCollection(c.id, [clip.id]),
        })),
        { label: "New collection…", onSelect: () => void addToCollection(null, [clip.id]) },
      ],
    },
  ];
  if (current && inCurrent) {
    items.push({
      label: `Remove from “${current.name}”`,
      onSelect: () =>
        void run(api.removeFromCollection(current.id, [clip.id]), { errorPrefix: "Couldn't remove" }).then(() => {
          void useData.getState().loadCollections();
          void useLibrary.getState().refresh();
        }),
    });
  }
  items.push(
    {
      label: ctx.hotkey ? `Edit hotkey (${formatTrigger(ctx.hotkey.trigger)})…` : "Assign hotkey…",
      onSelect: () => useUi.getState().editHotkey(ctx.hotkey ?? { ...newHotkey(clip.id), name: clip.name }),
    },
    { label: "Export as pack…", onSelect: () => void exportPack([clip.id], `${slugify(clip.name) || "clip"}.sounderpack`) },
    "separator",
    { label: "Delete…", danger: true, hint: "Del", onSelect: () => void deleteClips([clip]) },
  );
  return items;
}
