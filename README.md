# Sounder

A real-time **voice changer + soundboard for Windows** that plays into game voice chat (Valorant, CS2, Apex, Discord, …),
with **Sounder Deck**, an Android app that turns your phone into a Stream-Deck-style remote for your sound library.

- **Voice effects:** 18 presets (female, child, deep male, bass earthquake, robot, radio, demon, helium, auto-tune, …) with formant
  correction so voices sound natural, plus noise suppression, a voice gate / push-to-talk, and a hold-to-compare A/B button.
- **Soundboard:** clips are mixed into your mic so teammates hear them. Loudness normalization, a limiter, a spam guard and a
  panic button keep it polite.
- **Library:** favorites, collections, fuzzy search and dedicated filters for meme type (reaction, fail/sad, hype, suspense, …),
  Valorant agent / role / line type, mood, length and more.
- **Hotkeys and macros:** global shortcuts, mouse side buttons, double-tap and chord triggers, multi-step macros, per-game profiles.
- **Phone deck:** pair over your LAN with a QR code. Tap tiles to play, switch voice presets, mute, stop all, or hit panic.
- **Explore:** a curated trending-meme feed, Freesound search (CC-licensed), URL import (Myinstants, YouTube/TikTok/… via yt-dlp),
  and per-agent Valorant voice lines from the Valorant Wiki (preview, then add one, a section or all of them).

See [`PRD.md`](PRD.md) for the product spec, [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the design, and
[`docs/PROTOCOL.md`](docs/PROTOCOL.md) for the phone ⇄ PC protocol.

> **Hardware.** Everything in v1.0 runs on the CPU. A typical gaming laptop (for example, an RTX 3070 Ti laptop) uses only
> about 2–3% of one core for voice effects. See PRD Appendix C for laptop-specific tips.

---

## 1. Install and set up (Windows)

### 1.1 Install the virtual cable (one time)

Sounder sends your processed voice and clips to a **virtual audio cable**. Games then use that cable as their microphone.

1. Download **VB-Audio Virtual Cable** from <https://vb-audio.com/Cable/>. It is donationware. Check its license if you redistribute it.
2. Unzip it, right-click `VBCABLE_Setup_x64.exe` → **Run as administrator** → *Install Driver*, then **reboot**.
3. Open Windows **Sound settings**:
   - Make sure **"CABLE Input" is *not* your default playback device**. Set your headphones or speakers back as the default.
     Otherwise your game audio leaks into your mic.
   - Under *Recording* → **CABLE Output** → *Properties* → *Advanced*, untick **"Allow applications to take exclusive control"**.
     This lets Discord and the game share it.

VoiceMeeter or any other virtual cable also works. Sounder detects common ones automatically.

### 1.2 First run

The onboarding wizard walks you through each step:

1. **Set up the virtual mic:** Sounder checks for VB-Cable (or another virtual cable) and selects **CABLE Input (VB-Audio Virtual
   Cable)** as its output. If none is found it links to the download.
2. **Pick your mic and headphones:** your real mic, plus the headphones you want to hear clips (and optionally your own processed
   voice) on. Use a headset: laptop fans are loud and v1.0 has no echo cancellation.
3. **Set up your game:** the in-game settings from §1.3.
4. **Choose a voice:** try a few presets and use **Hold to compare (A/B)** to hear before/after.
5. **Push-to-talk:** pick a key not bound in your game, e.g. `Mouse4`, or use voice activation.
6. **Pair your phone (optional):** see §3.

### 1.3 Valorant

- *Settings → Audio → Voice Chat → **Input Device: CABLE Output (VB-Audio Virtual Cable)***
- **Party/Team Voice Activation: Open Mic.** Sounder's gate and push-to-talk decide when the mic is open. If you keep the game's
  push-to-talk instead, clips are only heard while you hold it. The optional *auto-press game PTT* works only outside
  competitive profiles.
- **Input volume: 100%.** Sounder handles gain and loudness.
- Test in the **Range** or a **Custom Game** with a friend before ranked.

Sounder never touches the game process, its memory or its files. It only reads the foreground window's executable name to switch
profiles. Misleading SFX (fake footsteps or spike sounds) are hidden in competitive profiles by default.

### 1.4 Discord and other apps

Select **CABLE Output (VB-Audio Virtual Cable)** as the input device. In Discord you can turn off its own noise suppression and
echo cancellation, since Sounder already does noise suppression. Games without a mic picker use the Windows *default* recording
device, so set CABLE Output as the default (and default communications) recording device for those.

### 1.5 Windows tips (especially laptops)

- **Communications ducking:** *Sound → More sound settings → Communications → "Do nothing"*. Otherwise Windows lowers other
  audio by 80% during calls.
- **OEM audio suites** (Nahimic, Sonic Studio, Dolby): turn off their mic processing, because it fights Sounder's processing.
- **Bluetooth headsets** switch to low-quality mono (HFP) when their mic is used. Prefer a wired or 2.4 GHz headset.
- **Battery:** plug in while gaming.

### 1.6 Updates

Sounder updates itself from this repository's [GitHub Releases](https://github.com/NarendraBuilds/sounder/releases).

- **Settings → Interface & About → Updates → Check for updates.** If a newer version exists you see its version and release
  notes. **Install and restart** downloads it with a progress bar, then Sounder closes. The installer runs with a progress
  window only (no questions, no admin prompt) and starts the new version.
- By default Sounder also checks once, a few seconds after it starts. When an update exists, an **Update to x.y.z** button
  appears in the top bar. Nothing is downloaded until you choose to install. Turn this off with *Check for updates when
  Sounder starts*.
- Every update is signed. Sounder checks the signature against a public key built into the app and refuses anything that
  doesn't match.
- Updates work from the first release that has the updater built in. If you installed an earlier build (for example a CI
  artifact), install the latest release from the Releases page once by hand.

---

## 2. Build from source

### 2.1 Desktop app (Windows)

Prerequisites:

- **Rust** (stable, MSVC toolchain) via <https://rustup.rs>
- **Visual Studio 2022 Build Tools** with the *Desktop development with C++* workload
- **WebView2 runtime** (preinstalled on Windows 11)
- **Bun** ≥ 1.3 (<https://bun.sh>)

```powershell
cd desktop
bun install
bun run tauri dev            # run the app with hot reload
bun run tauri build          # release build + NSIS installer -> target/release/bundle/nsis/
```

UI-only development works on any OS without Rust. `bun run dev` serves the UI in a browser against a built-in mock backend
(`desktop/src/lib/mock`).

### 2.2 Android deck

Prerequisites: JDK 17 and the Android SDK (Android Studio installs both).

```bash
cd android
./gradlew assembleDebug                 # -> app/build/outputs/apk/debug/app-debug.apk
./gradlew installDebug                  # install on a connected device (USB debugging on)
```

CI builds the Windows installer and the debug APK on every push (see `.github/workflows/ci.yml`; artifacts are attached to each run).
Those builds can't update themselves. Releases that can (signed installer, `latest.json`, and the APK) are published by
pushing a `vX.Y.Z` tag. See [`docs/RELEASING.md`](docs/RELEASING.md).

---

## 3. Pair your phone

1. On the PC: **Deck → Pair a phone**. A QR code and an 8-character code appear for 5 minutes.
2. On the phone: open **Sounder Deck → Scan QR code**. Alternatively, choose **Enter code manually**, type the host, port and
   pairing code, and confirm the fingerprint matches the one on the PC.
3. The first time, Windows Firewall asks whether Sounder may communicate on networks. Allow **Private networks**. If your Wi-Fi
   is marked *Public* (Windows 11's default for new networks), the pairing screen warns you. Switch it to Private under
   *Settings → Network & internet → Wi-Fi/Ethernet → your network → Network profile type → Private*.

The connection uses TLS with a self-signed certificate that the phone pins by fingerprint, plus a per-phone token. You can revoke
a phone from **Deck → Paired devices**.

**If the phone can't connect:** guest, campus and hotel Wi-Fi often isolate clients from each other. Try the Windows Mobile
Hotspot (the phone joins the PC), or USB: `adb reverse tcp:47820 tcp:47820`, then enter host `127.0.0.1` on the phone.

---

## 4. Getting sounds

- **Starter pack:** about 20 original, procedurally generated CC0 sound effects are installed on first run.
- **Drag and drop** audio files (wav, mp3, flac, ogg/vorbis, m4a/aac) onto the library. Sounder trims silence, normalizes
  loudness and auto-tags clips (meme type, Valorant agent / line type, …). Edits are non-destructive.
- **Explore view:**
  - **URL import** (the box at the top): paste a Myinstants, YouTube, TikTok, Reddit or X link. Sounder downloads `yt-dlp` on
    request. Install `ffmpeg` for best format support: Opus/WebM audio needs ffmpeg.
  - **Trending:** a curated list of well-known meme audio, linking to the source page.
  - **Freesound:** search CC-licensed sounds. Add your free API key from <https://freesound.org/apiv2/apply> in *Settings →
    Integrations*. Attribution is stored with each clip (see **Credits**).
  - **VALORANT agents:** Valorant voice lines are not bundled with Sounder (they are © Riot Games). Pick an agent to list
    their voice lines from the [Valorant Wiki](https://valorant.fandom.com/wiki/Category:Voice_lines), grouped by wiki
    section with transcripts. Press ▶ to preview a line, then **Add** it, **Add all (n)** for a section, or **Add all N** for
    the agent (two downloads at a time, with progress and Cancel). Added lines are tagged with the agent, role, line type and
    language, named after their transcript, and show **Added ✓**; adding again skips them. Another agent's reply in an
    interaction is tagged with that agent, and spike and ping lines are flagged as gameplay-misleading (hidden in
    competitive profiles). Lines are downloaded from the wiki
    straight to your PC for personal, non-commercial use: Sounder asks you to confirm that once and never hosts the audio.
    **Show N in Library** jumps to that agent's clips. Very new agents may have no lines on the wiki yet.
  - **Sources & tools:** every meme / Valorant source Sounder knows about, and the optional tools (yt-dlp, ffmpeg, whisper).
- **Packs:** select clips → *Export pack* writes a `.sounderpack` file you can share. Import with drag and drop.

**Rights:** imported audio is for personal use. Sounder never hosts or redistributes third-party audio. Respect each source's terms
and your teammates.

---

## 5. Development

| Command | What it does |
|---|---|
| `cargo test --workspace` | Rust unit and integration tests. The engine graph is tested without audio devices; the deck server is tested over real TLS. |
| `cargo test --workspace -- --ignored` | Hardware and live-network tests |
| `cargo clippy --workspace --all-targets` | Lints |
| `cargo check --target x86_64-pc-windows-msvc -p sounder-platform -p sounder-engine` | Type-check the Windows-only code from macOS/Linux (`rustup target add x86_64-pc-windows-msvc`) |
| `./scripts/gen-bindings.sh` | Regenerate the TypeScript types in `desktop/src/bindings` from `crates/sounder-model`. CI fails if they are stale. |
| `./scripts/bump-version.sh X.Y.Z` | Set the app version everywhere before tagging a release ([`docs/RELEASING.md`](docs/RELEASING.md)) |
| `cd desktop && bun test && bun run typecheck` | UI tests (happy-dom, mock backend) and type check |
| `cd android && ./gradlew testDebugUnitTest` | Android JVM tests (protocol codec, pairing, client state machine) |

Repository layout:

```
crates/sounder-model     shared types (serde + ts-rs): IPC and deck protocol source of truth
crates/sounder-dsp       effects, voice chain, limiter, noise suppression, gate, analysis, presets, starter pack
crates/sounder-engine    real-time audio graph + devices (cpal / WASAPI)
crates/sounder-platform  Windows integration (foreground app, MMCSS, mouse hook, SendInput, LAN addresses)
crates/sounder-library   SQLite library, import pipeline, search + facets, collections, hotkeys, profiles, packs
crates/sounder-content   sources registry, trending feed, Valorant agents, Freesound, URL import, whisper
crates/sounder-server    deck server (TLS WebSocket, pairing, mDNS)
desktop/src-tauri        Tauri 2 app: commands, hotkeys, profiles, spam guard, tray
desktop/src              React + TypeScript UI
android/                 Sounder Deck (Kotlin, Jetpack Compose)
```

## 6. Known limitations (v1.0)

- Needs a third-party virtual cable (VB-Cable or similar). Sounder's own signed virtual mic driver is planned for v1.1.
- AI voice conversion (RVC) is planned for v1.1 and will use the GPU.
- End-to-end voice latency is about 30–50 ms with standard Windows shared-mode audio. That is fine for voice chat, but it is
  not studio monitoring.
- No echo cancellation. Use a headset.
- Opus/WebM files need ffmpeg for import.

## License

UNLICENSED (private). Third-party components keep their own licenses. Starter-pack sounds are original CC0.
