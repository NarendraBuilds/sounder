/** Deck view (PRD FR-7.x): pairing, paired devices (status, RTT, last seen, revoke) and deck server settings. */
import type { DeckInfo, PairedDevice } from "../../bindings";
import { Badge, CommitField, Section, Toggle } from "../../components/controls";
import { Icon } from "../../components/Icon";
import { useNow } from "../../hooks/timing";
import { api } from "../../lib/api";
import { formatAgo } from "../../lib/format";
import { useApp } from "../../store/app";
import { confirmDialog } from "../../store/dialogs";
import { run } from "../../store/run";
import { toast } from "../../store/toasts";
import { PairingPanel } from "./PairingPanel";

/** Lowest/highest port the deck server may use. */
export const DECK_PORT_RANGE = [1024, 65535] as const;

/** Parse a port field: an integer in {@link DECK_PORT_RANGE}, else `null`. */
export function parsePort(text: string): number | null {
  const t = text.trim();
  if (!/^\d+$/.test(t)) return null;
  const n = Number(t);
  return n >= DECK_PORT_RANGE[0] && n <= DECK_PORT_RANGE[1] ? n : null;
}

/** `ab12cd…` → `AB12 CD34 …` for visual comparison. */
export function groupFingerprint(hex: string): string {
  return (hex.toUpperCase().match(/.{1,4}/g) ?? []).join(" ");
}

function DeviceRow({ device, now }: { device: PairedDevice; now: number }) {
  const revoke = async () => {
    const ok = await confirmDialog({
      title: `Revoke ${device.name}?`,
      message: "It will be disconnected and must be paired again to control Sounder.",
      confirmLabel: "Revoke",
      danger: true,
    });
    if (!ok) return;
    const done = await run(api.revokeDevice(device.id), { errorPrefix: "Couldn't revoke device" });
    if (done !== undefined) await useApp.getState().load();
  };
  return (
    <li className="device card">
      <Icon name="deck" size={22} />
      <div className="device-main">
        <span className="device-name">{device.name}</span>
        <span className="hint">
          {device.platform} · paired {formatAgo(device.pairedAt, now)}
        </span>
      </div>
      <div className="device-status">
        {device.connected ? <Badge tone="good">Connected</Badge> : <Badge>Offline</Badge>}
        {device.connected && device.rttMs !== null && <span className="mono" aria-label={`Round trip ${device.rttMs} milliseconds`}>{device.rttMs} ms</span>}
        <span className="hint">{device.connected ? "active now" : `last seen ${formatAgo(device.lastSeenAt, now)}`}</span>
      </div>
      <button type="button" className="btn btn-sm btn-danger" aria-label={`Revoke ${device.name}`} onClick={() => void revoke()}>
        Revoke
      </button>
    </li>
  );
}

function ServerStatus({ deck, enabled }: { deck: DeckInfo; enabled: boolean }) {
  return (
    <div className="kv small">
      <span>Server</span>
      <span>
        {deck.listening ? <Badge tone="good">Listening on {deck.port}</Badge> : <Badge>{enabled ? "Idle (starts when a device is paired or pairing)" : "Off"}</Badge>}
      </span>
      <span>Discovery</span>
      <span>{deck.mdnsAdvertising ? "Advertised on the LAN (mDNS)" : "Not advertised — phones use the saved address"}</span>
      <span>Addresses</span>
      <span className="mono">{deck.addresses.length ? deck.addresses.join(", ") : "No LAN address"}</span>
      <span>Certificate</span>
      <span className="mono fingerprint" title={deck.certSha256}>
        {groupFingerprint(deck.certSha256)}
      </span>
      {deck.lastError && (
        <>
          <span>Last error</span>
          <span className="bad-text" role="alert">
            {deck.lastError}
          </span>
        </>
      )}
    </div>
  );
}

function DeckSettingsPanel() {
  const settings = useApp((s) => s.state?.settings.deck);
  const deck = useApp((s) => s.state?.deck);
  const update = useApp((s) => s.updateSettings);
  if (!settings || !deck) return null;
  return (
    <Section title="Deck server">
      <Toggle label="Enable the deck server" checked={settings.enabled} onChange={(v) => void update((d) => void (d.deck.enabled = v))} hint="Lets paired phones on your network control Sounder." />
      <div className="grid-2">
        <CommitField
          label="Port"
          type="number"
          min={DECK_PORT_RANGE[0]}
          max={DECK_PORT_RANGE[1]}
          value={String(settings.port)}
          hint="Change only if another app uses it. Paired phones reconnect automatically."
          onCommit={(text) => {
            const port = parsePort(text);
            if (port === null) {
              toast("warning", `The port must be a whole number from ${DECK_PORT_RANGE[0]} to ${DECK_PORT_RANGE[1]}`);
              return false;
            }
            return update((d) => void (d.deck.port = port));
          }}
        />
        <CommitField
          label="Name shown on the phone"
          value={settings.serverName ?? ""}
          placeholder={deck.serverName}
          maxLength={40}
          onCommit={(text) => update((d) => void (d.deck.serverName = text.trim() || null))}
        />
      </div>
      <Toggle label="Favorites page first" checked={settings.favoritesPage} onChange={(v) => void update((d) => void (d.deck.favoritesPage = v))} />
      <Toggle label="One page per VALORANT agent" checked={settings.agentPages} onChange={(v) => void update((d) => void (d.deck.agentPages = v))} hint="Only agents that have clips get a page." />
      <ServerStatus deck={deck} enabled={settings.enabled} />
    </Section>
  );
}

/** Deck view: pairing, paired devices and server settings. */
export function DeckView() {
  const deck = useApp((s) => s.state?.deck);
  const enabled = useApp((s) => s.state?.settings.deck.enabled ?? false);
  const now = useNow(15_000);
  if (!deck) return null;
  const devices = [...deck.pairedDevices].sort((a, b) => Number(b.connected) - Number(a.connected) || (b.lastSeenAt ?? 0) - (a.lastSeenAt ?? 0));
  return (
    <div className="view deck-view">
      <header className="view-head">
        <h1>Deck</h1>
        <p className="hint">Collections marked “On deck”, your favorites and agent pages appear on the phone.</p>
      </header>
      <Section title="Pair a device">
        <PairingPanel enabled={enabled} />
      </Section>
      <Section title={`Paired devices (${devices.length})`}>
        {devices.length === 0 ? (
          <p className="hint">No devices yet. Pair a phone to use it as a deck.</p>
        ) : (
          <ul className="devices" aria-label="Paired devices">
            {devices.map((d) => (
              <DeviceRow key={d.id} device={d} now={now} />
            ))}
          </ul>
        )}
      </Section>
      <DeckSettingsPanel />
    </div>
  );
}
