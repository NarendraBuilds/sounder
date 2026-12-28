/** Hotkeys view (PRD FR-5.x): list of clip/macro hotkeys with enable toggles, the editor, and global shortcuts. */
import { useEffect, useMemo, useState } from "react";
import type { Hotkey } from "../../bindings";
import { Icon } from "../../components/Icon";
import { formatTrigger } from "../../lib/accelerator";
import { api } from "../../lib/api";
import { describeSteps, newHotkey } from "../../lib/macro";
import { useClipCache } from "../../store/clips";
import { useData } from "../../store/data";
import { run } from "../../store/run";
import { useUi } from "../../store/ui";
import { GlobalHotkeys } from "./GlobalHotkeys";
import { HotkeyEditor } from "./HotkeyEditor";

function HotkeyRow({ hotkey, describe, profileName }: { hotkey: Hotkey; describe(h: Hotkey): string; profileName: string }) {
  const edit = useUi((s) => s.editHotkey);
  const loadHotkeys = useData((s) => s.loadHotkeys);
  const label = hotkey.name || describe(hotkey);
  const toggle = async () => {
    useData.setState((s) => ({ hotkeys: s.hotkeys.map((h) => (h.id === hotkey.id ? { ...h, enabled: !h.enabled } : h)) }));
    const ok = await run(api.saveHotkey({ ...hotkey, enabled: !hotkey.enabled }), { errorPrefix: "Couldn't update hotkey" });
    if (!ok) await loadHotkeys();
  };
  return (
    <tr className={hotkey.enabled ? "" : "disabled"}>
      <td>
        <button type="button" role="switch" aria-checked={hotkey.enabled} aria-label={`Enable ${label}`} className={`switch small${hotkey.enabled ? " on" : ""}`} onClick={() => void toggle()}>
          <span className="switch-knob" />
        </button>
      </td>
      <td>
        <kbd>{formatTrigger(hotkey.trigger) || "—"}</kbd>
      </td>
      <td className="hk-name">
        <span>{label}</span>
        {hotkey.name && <span className="hint">{describe(hotkey)}</span>}
      </td>
      <td>{profileName}</td>
      <td className="row-actions">
        <button type="button" className="btn btn-sm" aria-label={`Edit ${label}`} onClick={() => edit(structuredClone(hotkey))}>
          <Icon name="edit" size={14} /> Edit
        </button>
      </td>
    </tr>
  );
}

/** Hotkeys view: hotkey/macro table, profile filter, global hotkeys and the editor. */
export function HotkeysView() {
  const hotkeys = useData((s) => s.hotkeys);
  const profiles = useData((s) => s.profiles);
  const presets = useData((s) => s.presets);
  const collections = useData((s) => s.collections);
  const draft = useUi((s) => s.hotkeyDraft);
  const edit = useUi((s) => s.editHotkey);
  const clipNames = useClipCache((s) => s.byId);
  const ensure = useClipCache((s) => s.ensure);
  const [scope, setScope] = useState<string>("all");

  useEffect(() => {
    ensure(hotkeys.flatMap((h) => h.steps.flatMap((s) => (s.type === "playClip" || s.type === "stopClip" ? [s.clipId] : []))));
  }, [hotkeys, ensure]);

  const describe = useMemo(
    () => (h: Hotkey) =>
      describeSteps(h.steps, {
        clip: (id) => clipNames[id]?.name,
        preset: (id) => presets.find((p) => p.id === id)?.name,
        collection: (id) => collections.find((c) => c.id === id)?.name,
      }),
    [clipNames, presets, collections],
  );

  const shown = hotkeys.filter((h) => scope === "all" || (scope === "global" ? h.profileId === null : h.profileId === scope));
  const profileName = (id: string | null) => (id ? (profiles.find((p) => p.id === id)?.name ?? id) : "All profiles");

  return (
    <div className="view hotkeys-view">
      <header className="view-head">
        <h1>Hotkeys</h1>
        <label className="inline-field">
          <span>Show</span>
          <select value={scope} onChange={(e) => setScope(e.currentTarget.value)} aria-label="Filter by profile">
            <option value="all">All hotkeys</option>
            <option value="global">Active in all profiles</option>
            {profiles.map((p) => (
              <option key={p.id} value={p.id}>
                {p.emoji} {p.name} only
              </option>
            ))}
          </select>
        </label>
        <button type="button" className="btn btn-primary" onClick={() => edit(newHotkey())}>
          <Icon name="plus" size={16} /> New hotkey
        </button>
      </header>

      {shown.length === 0 ? (
        <div className="empty card">
          <p className="empty-title">No hotkeys yet</p>
          <p>Right-click a clip → “Assign hotkey…”, or create a macro that plays clips, switches presets and more.</p>
        </div>
      ) : (
        <table className="hotkey-table card">
          <thead>
            <tr>
              <th scope="col">
                <span className="sr-only">Enabled</span>
              </th>
              <th scope="col">Trigger</th>
              <th scope="col">Action</th>
              <th scope="col">Profile</th>
              <th scope="col">
                <span className="sr-only">Actions</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {shown.map((h) => (
              <HotkeyRow key={h.id} hotkey={h} describe={describe} profileName={profileName(h.profileId)} />
            ))}
          </tbody>
        </table>
      )}

      <GlobalHotkeys />
      {draft && <HotkeyEditor key={draft.id || "new"} hotkey={draft} />}
    </div>
  );
}
