/** Settings → Profiles: per-game profiles (auto-detected by exe), pinning, and the profile editor. */
import { useState } from "react";
import type { GameBind, Profile } from "../../bindings";
import { Badge, Section, SelectField, TextField, Toggle } from "../../components/controls";
import { Icon } from "../../components/Icon";
import { api } from "../../lib/api";
import { deckPageOptions } from "../../lib/deckPages";
import { firstGrapheme } from "../../lib/labels";
import { pinProfile } from "../../store/actions";
import { useApp } from "../../store/app";
import { useData } from "../../store/data";
import { confirmDialog } from "../../store/dialogs";
import { run } from "../../store/run";
import { KeyRecorder } from "../hotkeys/KeyRecorder";

/** A blank user profile. */
export function newProfile(): Profile {
  return { id: "", name: "", emoji: "🎮", builtin: false, exeNames: [], presetId: null, deckPageId: null, competitive: false, gameBinds: [], setupHint: null };
}

/** `"a.exe, b.exe\nc.exe"` → `["a.exe", "b.exe", "c.exe"]` (trimmed, deduped). */
export function parseExeNames(text: string): string[] {
  return [...new Set(text.split(/[\n,;]+/).map((s) => s.trim()).filter(Boolean))];
}

function GameBindsEditor({ binds, onChange }: { binds: GameBind[]; onChange(b: GameBind[]): void }) {
  const set = (i: number, b: GameBind) => onChange(binds.map((x, j) => (j === i ? b : x)));
  return (
    <fieldset className="game-binds">
      <legend>Game key binds</legend>
      <p className="hint">Keys the game uses — Sounder warns when a hotkey would clash with them.</p>
      <ul>
        {binds.map((b, i) => (
          <li key={i} className="bind-row">
            <KeyRecorder label={`Bind ${i + 1} key`} value={b.accelerator} onChange={(accelerator) => set(i, { ...b, accelerator })} />
            <TextField label={`Bind ${i + 1} action`} value={b.action} placeholder="e.g. Team voice (PTT)" onChange={(action) => set(i, { ...b, action })} />
            <button type="button" className="icon-btn danger" aria-label={`Remove bind ${i + 1}`} onClick={() => onChange(binds.filter((_, j) => j !== i))}>
              <Icon name="trash" size={14} />
            </button>
          </li>
        ))}
      </ul>
      <button type="button" className="btn btn-sm" onClick={() => onChange([...binds, { accelerator: "", action: "" }])}>
        <Icon name="plus" size={14} /> Add bind
      </button>
    </fieldset>
  );
}

function ProfileEditor({ profile, onDone }: { profile: Profile; onDone(saved: Profile | null): void }) {
  const [draft, setDraft] = useState<Profile>(() => structuredClone(profile));
  const [exeText, setExeText] = useState(profile.exeNames.join("\n"));
  const [busy, setBusy] = useState(false);
  const presets = useData((s) => s.presets);
  const collections = useData((s) => s.collections);
  const agents = useData((s) => s.agents);
  const deck = useApp((s) => s.state?.settings.deck);
  const pages = deckPageOptions(collections, agents, { favoritesPage: deck?.favoritesPage ?? true, agentPages: deck?.agentPages ?? true });
  const isNew = profile.id === "";
  const patch = (p: Partial<Profile>) => setDraft((d) => ({ ...d, ...p }));

  const save = async () => {
    setBusy(true);
    const next: Profile = { ...draft, exeNames: parseExeNames(exeText), gameBinds: draft.gameBinds.filter((b) => b.accelerator) };
    const saved = await run(api.saveProfile(next), { errorPrefix: "Couldn't save profile", success: `Saved “${draft.name.trim() || "profile"}”` });
    setBusy(false);
    if (!saved) return;
    await useData.getState().loadProfiles();
    onDone(saved);
  };

  const remove = async () => {
    if (!(await confirmDialog({ title: `Delete profile “${profile.name}”?`, message: "Hotkeys limited to it become active in all profiles.", confirmLabel: "Delete", danger: true }))) return;
    const ok = await run(api.deleteProfile(profile.id), { errorPrefix: "Couldn't delete profile" });
    if (ok === undefined) return;
    await Promise.all([useData.getState().loadProfiles(), useData.getState().loadHotkeys()]);
    onDone(null);
  };

  return (
    <section className="card profile-editor" aria-label={isNew ? "New profile" : `Edit profile ${profile.name}`}>
      <div className="grid-emoji">
        <div className="field">
          <label htmlFor="profile-emoji">Emoji</label>
          <input id="profile-emoji" className="emoji-input" value={draft.emoji} onChange={(e) => patch({ emoji: firstGrapheme(e.currentTarget.value) || draft.emoji })} />
        </div>
        <TextField label="Name" value={draft.name} onChange={(name) => patch({ name })} maxLength={40} />
      </div>
      <div className="field">
        <label htmlFor="profile-exes">Game executables</label>
        <textarea id="profile-exes" rows={2} value={exeText} placeholder="VALORANT-Win64-Shipping.exe" onChange={(e) => setExeText(e.currentTarget.value)} />
        <p className="hint">One per line. The profile switches on when one of these has focus. Leave empty for a manual-only profile.</p>
      </div>
      <div className="grid-2">
        <SelectField
          label="Voice preset when active"
          value={draft.presetId ?? ""}
          options={[{ value: "", label: "Keep the current preset" }, ...presets.filter((p) => !p.requiresGpu).map((p) => ({ value: p.id, label: `${p.emoji} ${p.name}` }))]}
          onChange={(v) => patch({ presetId: v || null })}
        />
        <SelectField
          label="Deck page when active"
          value={draft.deckPageId ?? ""}
          options={[{ value: "", label: "Keep the current page" }, ...pages.map((p) => ({ value: p.id, label: p.label })), ...(draft.deckPageId && !pages.some((p) => p.id === draft.deckPageId) ? [{ value: draft.deckPageId, label: draft.deckPageId }] : [])]}
          onChange={(v) => patch({ deckPageId: v || null })}
        />
      </div>
      <Toggle label="Competitive game" checked={draft.competitive} onChange={(competitive) => patch({ competitive })} hint="Hides misleading callouts and disables auto-press of the game's PTT key." />
      <GameBindsEditor binds={draft.gameBinds} onChange={(gameBinds) => patch({ gameBinds })} />
      <div className="field">
        <label htmlFor="profile-hint">Voice chat setup notes</label>
        <textarea id="profile-hint" rows={2} value={draft.setupHint ?? ""} onChange={(e) => patch({ setupHint: e.currentTarget.value || null })} />
      </div>
      <footer className="row end">
        {!isNew && !profile.builtin && (
          <button type="button" className="btn btn-danger" disabled={busy} onClick={() => void remove()}>
            <Icon name="trash" size={16} /> Delete
          </button>
        )}
        <span className="spacer" />
        <button type="button" className="btn" onClick={() => onDone(null)}>
          Cancel
        </button>
        <button type="button" className="btn btn-primary" disabled={busy || !draft.name.trim()} onClick={() => void save()}>
          {busy ? "Saving…" : "Save profile"}
        </button>
      </footer>
    </section>
  );
}

/** Settings → Profiles: per-game profiles (auto-detected by exe), pinning and the profile editor. */
export function ProfilesPanel() {
  const profiles = useData((s) => s.profiles);
  const activeId = useApp((s) => s.state?.activeProfileId);
  const pinned = useApp((s) => s.state?.settings.ui.pinnedProfileId ?? null);
  const [editing, setEditing] = useState<Profile | null>(null);

  return (
    <>
      <Section
        title="Game profiles"
        description="Profiles switch your preset, deck page and hotkeys when a game has focus."
        actions={
          <button type="button" className="btn btn-sm" onClick={() => setEditing(newProfile())}>
            <Icon name="plus" size={14} /> New profile
          </button>
        }
      >
        <Toggle label="Switch automatically from the game in focus" checked={pinned === null} onChange={(auto) => void pinProfile(auto ? null : (activeId ?? null))} />
        <ul className="profiles" aria-label="Profiles">
          {profiles.map((p) => (
            <li key={p.id} className={`profile-row${p.id === activeId ? " active" : ""}`}>
              <span className="profile-emoji" aria-hidden="true">
                {p.emoji}
              </span>
              <div className="profile-main">
                <span className="profile-name">{p.name}</span>
                <span className="hint">{p.exeNames.length ? p.exeNames.join(", ") : "Manual only"}</span>
              </div>
              <div className="chips small">
                {p.id === activeId && <Badge tone="good">Active</Badge>}
                {p.id === pinned && <Badge tone="accent">Pinned</Badge>}
                {p.competitive && <Badge tone="warn">Competitive</Badge>}
                {p.builtin && <Badge>Built-in</Badge>}
              </div>
              <button type="button" className="btn btn-sm" aria-label={`Use ${p.name} now`} disabled={p.id === pinned} onClick={() => void pinProfile(p.id)}>
                Use now
              </button>
              <button type="button" className="btn btn-sm" aria-label={`Edit ${p.name}`} onClick={() => setEditing(structuredClone(p))}>
                <Icon name="edit" size={14} /> Edit
              </button>
            </li>
          ))}
        </ul>
      </Section>
      {editing && <ProfileEditor key={editing.id || "new"} profile={editing} onDone={() => setEditing(null)} />}
    </>
  );
}
