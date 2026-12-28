/** Mock handlers: Android deck pairing window, fake phone scan, paired-device management. */
import type { PairedDevice, PairingInfo } from "../../bindings";
import { placeholderQrSvg } from "./media";
import type { MockState } from "./state";
import type { HandlerGroup } from "./types";

type DeckCommands = "get_deck_info" | "begin_pairing" | "cancel_pairing" | "revoke_device";

/** Pairing code alphabet (no 0/O/1/I). */
export const PAIR_ALPHABET = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/** Pairing window length. */
export const PAIRING_WINDOW_MS = 5 * 60_000;

const FAKE_PHONES = ["Pixel 9 Pro", "Galaxy S24", "OnePlus 12", "Nothing Phone (2)"];

function randomCode(): string {
  let out = "";
  for (let i = 0; i < 8; i++) out += PAIR_ALPHABET[Math.floor(Math.random() * PAIR_ALPHABET.length)];
  return out;
}

/** "3f9a1c0b…" -> "3F9A 1C0B". */
export function shortFingerprint(sha: string): string {
  const hex = sha.slice(0, 8).toUpperCase();
  return `${hex.slice(0, 4)} ${hex.slice(4, 8)}`;
}

/** Deck info, pairing window (with simulated scan) and device revocation handlers. */
export function deckHandlers(s: MockState): HandlerGroup<DeckCommands> {
  let expiryTimer: ReturnType<typeof setTimeout> | null = null;
  let scanTimer: ReturnType<typeof setTimeout> | null = null;

  const clearTimers = () => {
    s.clearTimeout(expiryTimer);
    s.clearTimeout(scanTimer);
    expiryTimer = null;
    scanTimer = null;
  };

  const deckInfo = () => s.appState().deck;

  return {
    get_deck_info: () => deckInfo(),

    begin_pairing: async () => {
      if (!s.settings.deck.enabled) throw new Error("The deck server is off. Enable it in Settings → Deck first");
      await s.sleep(120);
      clearTimers();
      s.deck.listening = true;
      const code = randomCode();
      const port = s.settings.deck.port;
      const serverName = s.settings.deck.serverName ?? s.deck.serverName;
      const hosts = [...(s.pairingHosts ?? s.deck.addresses)];
      const uri = `sounder://pair?v=1&h=${encodeURIComponent(hosts.join(","))}&p=${port}&c=${code}&fp=${s.deck.certSha256}&id=${s.deck.serverId}&n=${encodeURIComponent(serverName)}`;
      const info: PairingInfo = {
        code,
        uri,
        qrSvg: placeholderQrSvg(uri),
        expiresAt: s.now() + PAIRING_WINDOW_MS,
        hosts,
        port,
        fingerprintShort: shortFingerprint(s.deck.certSha256),
      };
      s.pairing = info;
      expiryTimer = s.setTimeout(() => {
        if (s.pairing?.code !== code) return;
        s.pairing = null;
        s.toast("info", "Pairing window expired");
        s.emitState();
      }, PAIRING_WINDOW_MS);
      const after = s.opts.autoPairAfterMs;
      if (after !== null) {
        scanTimer = s.setTimeout(() => {
          if (s.pairing?.code !== code) return;
          const name = FAKE_PHONES[s.deck.pairedDevices.length % FAKE_PHONES.length]!;
          const now = s.now();
          const device: PairedDevice = { id: s.newId("dev"), name, platform: "android 15", pairedAt: now, lastSeenAt: now, connected: true, rttMs: 12 + Math.floor(Math.random() * 20) };
          s.deck.pairedDevices = [...s.deck.pairedDevices, device];
          s.pairing = null;
          clearTimers();
          s.toast("success", `${name} paired`);
          s.emitState();
        }, after);
      }
      s.emitState();
      return structuredClone(info);
    },

    cancel_pairing: () => {
      clearTimers();
      s.pairing = null;
      s.emitState();
      return null;
    },

    revoke_device: ({ deviceId }) => {
      const dev = s.deck.pairedDevices.find((d) => d.id === deviceId);
      if (!dev) throw new Error(`Unknown device: ${deviceId}`);
      s.deck.pairedDevices = s.deck.pairedDevices.filter((d) => d.id !== deviceId);
      s.toast("info", `${dev.name} can no longer control Sounder`);
      s.emitState();
      return null;
    },
  };
}
