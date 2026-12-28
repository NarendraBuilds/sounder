/** Deck pairing window (PRD FR-7.x): QR code, manual code, hosts/port, fingerprint and a live countdown. */
import { useEffect, useRef } from "react";
import type { PairingInfo } from "../../bindings";
import { Icon } from "../../components/Icon";
import { useNow } from "../../hooks/timing";
import { formatCountdown } from "../../lib/format";
import { useApp } from "../../store/app";
import { toast } from "../../store/toasts";
import { useUi } from "../../store/ui";

/** Where Windows switches a network from Public to Private. */
export const PRIVATE_NETWORK_FIX = "Settings → Network & internet → Wi-Fi/Ethernet → your network → Network profile type → Private";

/** The QR SVG as an `<img>`-safe data URL (never injected as markup). */
export function qrDataUrl(svg: string): string {
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

/** `ABCD2345` → `ABCD 2345` for reading aloud / typing. */
export function groupCode(code: string): string {
  return code.replace(/(.{4})(?=.)/g, "$1 ");
}

/**
 * The server's current addresses when the open pairing code lists others (DHCP renewal, another
 * network), else `null`. Only a listening server with at least one address counts.
 */
export function changedHosts(pairing: PairingInfo, deck: { listening: boolean; addresses: string[] } | undefined): string[] | null {
  if (!deck?.listening || deck.addresses.length === 0) return null;
  const same = deck.addresses.length === pairing.hosts.length && deck.addresses.every((a, i) => a === pairing.hosts[i]);
  return same ? null : deck.addresses;
}

/** Renewals of the pairing code for one changed set of addresses (the second covers a stale reply). */
export const MAX_RENEWALS_PER_ADDRESS_SET = 2;

/** Open pairing window. Clears itself when the code expires; renews itself when the PC's address changes. */
export function ActivePairing({ pairing }: { pairing: PairingInfo }) {
  const now = useNow(250);
  const clear = useUi((s) => s.clearPairing);
  const cancel = useUi((s) => s.cancelPairing);
  const begin = useUi((s) => s.beginPairing);
  const deck = useApp((s) => s.state?.deck);
  const remaining = pairing.expiresAt - now;
  const expired = remaining <= 0;

  const announced = useRef(false);
  useEffect(() => {
    if (!expired || announced.current) return;
    announced.current = true;
    clear();
    toast("info", "Pairing code expired. Start again to pair a phone.");
  }, [expired, clear]);

  // The QR code carries the addresses: a stale one sends the phone to the wrong place.
  const moved = changedHosts(pairing, deck)?.join(",") ?? null;
  // A renewal can still come back with the old hosts (the server's network cache lagging), so
  // each address set gets a second try, but no more (never a renewal loop).
  const renewedFor = useRef<{ moved: string; tries: number } | null>(null);
  useEffect(() => {
    if (moved === null || expired) return;
    const last = renewedFor.current;
    const tries = last?.moved === moved ? last.tries : 0;
    if (tries >= MAX_RENEWALS_PER_ADDRESS_SET) return;
    renewedFor.current = { moved, tries: tries + 1 };
    void begin();
  }, [moved, expired, begin, pairing.code]);

  return (
    <div className="pairing" aria-live="polite">
      <img className="qr" src={qrDataUrl(pairing.qrSvg)} alt="Pairing QR code — scan it with the Sounder Deck app" width={220} height={220} />
      <div className="pairing-info">
        <p>
          Open <strong>Sounder Deck</strong> on your phone and scan the code, or type it in manually.
        </p>
        <div className="kv">
          <span>Code</span>
          <span className="pair-code" aria-label={`Pairing code ${pairing.code.split("").join(" ")}`}>
            {groupCode(pairing.code)}
          </span>
          <span>Address</span>
          <span className="mono">
            {pairing.hosts.length ? pairing.hosts.map((h) => `${h}:${pairing.port}`).join(" · ") : `port ${pairing.port} (no LAN address found)`}
          </span>
          <span>Fingerprint</span>
          <span className="mono" title="Check that the phone shows the same characters">
            {pairing.fingerprintShort}
          </span>
          <span>Expires in</span>
          <span className="countdown" role="timer" aria-label={`Expires in ${formatCountdown(remaining)}`}>
            {formatCountdown(remaining)}
          </span>
        </div>
        {deck?.publicNetwork && (
          <p className="callout warn" role="alert">
            Windows treats this network as <strong>Public</strong>, so its firewall blocks the phone. Switch it to Private: {PRIVATE_NETWORK_FIX}.
          </p>
        )}
        <p className="hint">
          Phone and PC must be on the same Wi-Fi. If the phone can't connect, make sure Windows treats the network as Private (not Public) and that Sounder is
          allowed through the Windows firewall.
        </p>
        <button type="button" className="btn" onClick={() => void cancel()}>
          <Icon name="close" size={16} /> Cancel pairing
        </button>
      </div>
    </div>
  );
}

/** "Pair a phone" call to action, or the open pairing window. */
export function PairingPanel({ enabled }: { enabled: boolean }) {
  const pairing = useUi((s) => s.pairing);
  const begin = useUi((s) => s.beginPairing);
  if (pairing) return <ActivePairing pairing={pairing} />;
  return (
    <div className="pairing-cta">
      <Icon name="qr" size={40} />
      <div>
        <p>Turn an Android phone or tablet into a touch soundboard and voice remote.</p>
        <button type="button" className="btn btn-primary" disabled={!enabled} onClick={() => void begin()}>
          <Icon name="qr" size={16} /> Pair a phone
        </button>
        {!enabled && <p className="hint">Turn on the deck server below first.</p>}
      </div>
    </div>
  );
}
