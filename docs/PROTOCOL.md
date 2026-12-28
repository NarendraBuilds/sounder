# Sounder Deck protocol v1

The Android app ("Sounder Deck") controls the desktop app over the LAN. The Rust types in
`crates/sounder-model/src/deck.rs` are authoritative; this document describes the behaviour around them.
TypeScript renderings of the same types are in `desktop/src/bindings/DeckClientMsg.ts` and
`DeckServerMsg.ts`.

## 1. Discovery

* mDNS / DNS-SD service type `_sounder._tcp.local.`. The instance name is the server name, e.g. `Gaming Rig`.
* TXT records:
  * `id`: server id (`srv_…`)
  * `name`: server name
  * `proto`: protocol version (`1`)
  * `fp`: the first 16 hex chars of the certificate SHA-256, for display only.
* The service is announced on the desktop's LAN IPv4 adapters only (no VPN, CGNAT or virtual adapters). Its
  addresses follow the adapters: when DHCP or a network switch changes them, the desktop re-announces within a few seconds.
* Discovery is a convenience only. Pairing always uses the QR code or manual code, which carries the full fingerprint.
* Some routers block multicast. The phone must also accept manual `host:port` entry. The default port is **47820**.

## 2. Transport and trust

* `wss://<host>:<port>/ws`. TLS 1.2+ with a **self-signed** certificate (ECDSA P-256) that the desktop generates once and keeps.
* **Certificate pinning:** the client does *not* validate the certificate against a CA. Instead it compares
  `SHA-256(leaf certificate DER)` with the `fp` value from the pairing QR, as lowercase hex.
  * On mismatch it refuses to connect.
  * After pairing, it stores the fingerprint together with the device credentials.
* Hostname verification is skipped, because the certificate is pinned and LAN IPs change.
* `GET https://<host>:<port>/health` returns `{"ok":true,"proto":1,"serverId":"srv_…","name":"…"}`. It requires no auth and is used for diagnostics.
* Frames are UTF-8 JSON text frames, one message per frame. Binary frames are ignored.
* Heartbeats:
  * The client sends `ping` every 5 s.
  * The server drops connections that are silent for more than 15 s.
  * The client should reconnect with exponential backoff (0.5 s → 8 s).

## 3. Pairing

1. The user clicks **Pair a phone** on the desktop. The desktop opens a pairing window (5 minutes) and shows:
   * A QR code for `sounder://pair?v=1&h=<ip>[,<ip>…]&p=<port>&c=<code>&fp=<sha256-hex>&id=<server-id>&n=<urlencoded name>`
   * The 8-character `code` (alphabet `ABCDEFGHJKLMNPQRSTUVWXYZ23456789`)
   * The host list and port, for manual entry.
2. The phone scans the QR, or the user enters host, port and code by hand. With manual entry there is no fingerprint,
   so the phone shows the server's fingerprint on first connect and asks the user to confirm it against
   `fingerprint_short` on the desktop (trust on first use). `fingerprint_short` is the first 8 hex chars of the
   fingerprint, uppercase and grouped in fours (`AB12 CD34`), exactly as the phone shows them.
   If the desktop's addresses change while the window is open, it starts a new window with a new QR code and code.
3. The phone tries each host in order and connects to the first that answers. It then sends:
   ```json
   {"op":"pair","pairingCode":"ABCD2345","deviceName":"Pixel 8","platform":"android 15","proto":1,"appVersion":"1.0.0"}
   ```
4. The server replies:
   * Success: `{"ev":"paired","deviceId":"d_…","token":"<base64url 32 bytes>","serverId":"srv_…","serverName":"…"}`,
     then behaves as if `hello` had succeeded (see §4). The code is single-use, and the pairing window closes.
   * Failure: `{"ev":"error","code":"invalidPairingCode"|"pairingExpired",…}`, then close with 4401.
5. The phone stores `serverId`, `serverName`, hosts, port, fingerprint, `deviceId` and `token` (encrypted at rest when possible).
   More than one server can be stored.

## 4. Session

The first client message must be `hello` or `pair`, and it must arrive within 5 s. Otherwise the server closes with **4401**.

```json
{"op":"hello","deviceId":"d_…","token":"…","proto":1,"appVersion":"1.0.0"}
```

* Bad or unknown token: `error{code:"unauthorized"}`, then close 4401. The client forgets these credentials only if it also receives `revoked`, or gets close code 4403.
* `proto` mismatch: `error{code:"protocolMismatch"}`, then close **4426**.
* Success: the server sends, in order:
  1. `welcome`
  2. `librarySnapshot`
  3. `state`

  Broadcasts produced while the token was being checked (`playback`, `libraryDelta`, `state`, …) are not lost.
  They follow these three frames, so nothing reaches the client before its snapshot.
* A device revoked on the desktop while its `hello` is being checked gets `revoked` and close 4403, the same as a
  revoked device that was already connected.

### Library sync

* `librarySnapshot{version, clips, pages, presets, taxonomy}` is the full state. The client replaces everything it holds.
* `libraryDelta{baseVersion, version, upserts, deletes, pages?}`:
  * Apply it only if `baseVersion == clientVersion`. Otherwise send `requestSnapshot`.
  * `pages`, when present, replaces the whole page list.
* `clips` contains only visible clips. Hidden content (explicit, ear-rape, misleading in competitive profiles) is
  filtered on the server, so the phone never needs to filter it.
* `facets` on each `DeckClip` includes stored and derived facets, so the phone can filter offline using `taxonomy`.

### Commands (client → server)

| op | fields | notes |
|---|---|---|
| `ping` | `ts` (client ms) | answered by `pong{ts, serverTs}`; RTT = now − ts |
| `play` | `clipId` | Result arrives as `playback` events, or as `rateLimited`/`error`. For `holdToPlay` clips the client must send `release` on finger up. |
| `release` | `clipId` | If the connection drops while a `holdToPlay` clip is still held, the server releases it. |
| `stop` | `clipId` | |
| `stopAll` | | |
| `panic` | | stops everything and bypasses FX (same as the desktop panic hotkey) |
| `setPreset` | `presetId` | |
| `setFx` | `enabled` | |
| `setMicMuted` | `muted` | |
| `setVolume` | `target` (`soundboard`/`voice`/`monitor`), `db` | |
| `toggleFavorite` | `clipId` | causes a `libraryDelta` |
| `reorderFavorites` | `clipIds` | causes a `libraryDelta` with `pages` |
| `query` | `requestId`, `query` (`ClipQuery`) | answered by `queryResult{requestId, clipIds, total}`; optional, since the phone can filter locally |
| `preview` | `requestId`, `clipId` | answered by `previewData` (mono 16-bit WAV, 24 kHz, at most 8 s, base64). Plays **on the phone** only. |
| `requestSnapshot` | | answered by `librarySnapshot` |

Unknown `op` values produce `error{code:"badRequest"}`, and the connection stays open. Unknown fields are ignored.

### Events (server → client)

| ev | when |
|---|---|
| `playback{clipId, state, posMs, durMs}` | `state` is `queued`, `playing` or `stopped`. Sent at start, at stop, and about every 250 ms while playing. Broadcast to all decks. |
| `state{fxEnabled, presetId, micMuted, gateOpen, soundboardDb, voiceDb, monitorDb, activeProfileId?, activeProfileName?}` | on any change, at most 10/s |
| `rateLimited{clipId, retryAfterMs}` | spam guard refused a `play` |
| `showPage{pageId}` | a desktop macro switched the deck page |
| `revoked` | the device was removed on the desktop; the server then closes with 4403 |
| `error{code, message, requestId?}` | error codes: `unauthorized`, `invalidPairingCode`, `pairingExpired`, `protocolMismatch`, `unknownClip`, `badRequest`, `rateLimited`, `internal` |

### Close codes

| code | meaning | client action |
|---|---|---|
| 4401 | not authenticated in time or bad credentials | show a "Pair again" option, and do not loop reconnecting |
| 4403 | revoked | delete the stored credentials |
| 4426 | protocol mismatch | show an "Update the app" message |
| 1001 | server shutting down | reconnect with backoff |

## 5. Limits

* Max frame size is 1 MiB, except `previewData`, which can be up to about 600 KiB.
* `play` requests go through the desktop spam guard (default: 2 s between starts, 10 per minute). Panic and stop are never limited.
* The per-connection outbound queue holds 256 frames. If it overflows, the server closes the connection with 1008, and the client reconnects.

## 6. Example session

```
→ {"op":"hello","deviceId":"d_7f…","token":"…","proto":1,"appVersion":"1.0.0"}
← {"ev":"welcome","serverId":"srv_1a…","serverName":"Gaming Rig","proto":1,"appVersion":"0.1.0","deviceId":"d_7f…"}
← {"ev":"librarySnapshot","version":42,"clips":[…],"pages":[…],"presets":[…],"taxonomy":[…]}
← {"ev":"state","fxEnabled":true,"presetId":"p_female_natural","micMuted":false,"gateOpen":false,"soundboardDb":-3.0,"voiceDb":0.0,"monitorDb":-6.0,"activeProfileId":"pr_valorant","activeProfileName":"VALORANT"}
→ {"op":"play","clipId":"c_9b…"}
← {"ev":"playback","clipId":"c_9b…","state":"playing","posMs":0,"durMs":1800}
← {"ev":"playback","clipId":"c_9b…","state":"stopped","posMs":1800,"durMs":1800}
```
