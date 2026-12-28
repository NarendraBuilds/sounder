/** Deck pairing window (PRD FR-7.x): QR code, manual code, hosts/port, fingerprint and a live countdown. */
import { useEffect, useRef } from "react";
import type { PairingInfo } from "../../bindings";
import { Icon } from "../../components/Icon";
import { useNow } from "../../hooks/timing";
import { formatCountdown } from "../../lib/format";
import { toast } from "../../store/toasts";
import { useUi } from "../../store/ui";

/** The QR SVG as an `<img>`-safe data URL (never injected as markup). */
export function qrDataUrl(svg: string): string {
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

/** `ABCD2345` → `ABCD 2345` for reading aloud / typing. */
export function groupCode(code: string): string {
  return code.replace(/(.{4})(?=.)/g, "$1 ");
}

/** Open pairing window. Clears itself when the code expires. */
export function ActivePairing({ pairing }: { pairing: PairingInfo }) {
  const now = useNow(250);
  const clear = useUi((s) => s.clearPairing);
  const cancel = useUi((s) => s.cancelPairing);
  const remaining = pairing.expiresAt - now;
  const expired = remaining <= 0;

  const announced = useRef(false);
  useEffect(() => {
    if (!expired || announced.current) return;
    announced.current = true;
    clear();
    toast("info", "Pairing code expired. Start again to pair a phone.");
  }, [expired, clear]);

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
        <p className="hint">Phone and PC must be on the same Wi-Fi. If the phone can't connect, allow Sounder through the Windows firewall (private networks).</p>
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
