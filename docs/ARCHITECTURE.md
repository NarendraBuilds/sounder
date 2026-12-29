# Sounder architecture

This document covers the implementation of PRD v1.0, which includes milestones M1 (desktop MVP), M2 (Android deck) and most of M3 (import and Explore).
See `PRD.md` for the product requirements.

## Repository layout

```
Cargo.toml                 Rust workspace
crates/
  sounder-model/           Shared types (serde + ts-rs). The source of truth for IPC and the deck protocol.
  sounder-dsp/             Effects, voice chain, limiter, noise suppression, gate, analysis, rendering, presets, starter pack
  sounder-platform/        Windows integration: foreground exe, MMCSS, mouse side-button hook, SendInput, LAN IPs
  sounder-engine/          Real-time audio graph and devices (cpal/WASAPI). Virtual mic output and monitor
  sounder-library/         SQLite library, import pipeline, queries and facets, collections, hotkeys, profiles, devices, packs
  sounder-content/         Source registry, trending feed, Valorant agents and wiki voice lines, Freesound, URL import (yt-dlp), whisper
  sounder-server/          Deck server: TLS WebSocket, pairing, mDNS
desktop/
  src-tauri/               Tauri 2 app that wires everything together: commands, hotkeys, profiles, spam guard, tray
  src/                     React 19 + TypeScript UI (Vite, Bun). src/lib/api.ts is the IPC contract
  src/bindings/            Generated TS types (scripts/gen-bindings.sh). Do not edit by hand
android/                   Sounder Deck. Kotlin + Jetpack Compose
docs/                      ARCHITECTURE.md (this file) and PROTOCOL.md (deck protocol)
scripts/                   gen-bindings.sh and similar helpers
```

## Process model

There is one desktop process (Rust) and the WebView2 UI process. Audio never passes through the UI.

```
                ┌───────────── Tauri app (Rust) ─────────────┐
 Global hotkeys ─► hotkey mgr ─┐                             │
 Mouse4/5 hook ─►              ├─► AppCore ─► Engine (cpal) ─┼─► VB-Cable "CABLE Input"  ─► game / Discord mic
 Deck (WSS)    ─► DeckServer ──┤      │                      │   headphones (monitor)
 UI (IPC)      ─► commands ────┘      ├─► Library (SQLite)   │
                                      └─► ContentService     │
                └────────────────────────────────────────────┘
```

* The **virtual mic** is the playback side of a virtual cable driver. For the MVP that is VB-Audio CABLE, which the user installs.
  * Games select the capture side ("CABLE Output") as their microphone.
  * The custom kernel audio driver from PRD §10.1 is deferred.
* **Engine clocking:** the virtual-output callback is the master. Capture feeds an SPSC ring. The monitor has its own ring.
  * A drift-compensating resampler keeps the ring fill steady.
  * The DSP runs on 480-sample (10 ms) blocks at 48 kHz mono.
* **Real-time safety:** no allocation, locks or I/O on the audio thread.
  * Control messages travel through lock-free rings.
  * Voice chains are built on a worker thread and swapped in.
  * Old objects go back through a garbage ring to be dropped elsewhere.

## Key decisions and how they differ from the PRD

| Topic | PRD | Implementation (v1.0) | Why |
|---|---|---|---|
| Pitch and formant | Rubber Band (commercial license) or in-house | In-house STFT phase vocoder with cepstral-envelope formant preservation | No GPL or commercial dependency |
| Convolution reverb (Cave/Stadium) | bundled IRs | Algorithmic (Freeverb-style) and early reflections | No IR licensing; smaller app |
| Noise suppression | RNNoise or DeepFilterNet | `nnnoiseless` (Rust port of RNNoise, BSD-3) | Pure Rust, 480-sample frames match the engine block size |
| Clip storage | Opus at import | Original file kept; edits are non-destructive and rendered at play time with an LRU cache | symphonia has no Opus decoder; keeping the original means edits are lossless and reversible |
| Virtual mic | own driver later, VB-Cable at first | VB-Cable / VoiceMeeter / any virtual cable, auto-detected | Driver signing is out of scope for v1.0 |
| AI voices (RVC) | v1.1 | Not implemented. `Preset.requires_gpu` and `EffectSpec` leave room for an `AiVoice` block | v1.1 |
| TLS | n/a | rustls with the **ring** provider and an rcgen self-signed cert pinned by SHA-256 | avoids aws-lc and its cmake/NASM build requirements |
| Valorant voice lines | valorant-api.com | valorant-api.com gives agent metadata only (its `voiceLine` is `null`). Lines come from the Valorant Wiki `<Agent>/Quotes` pages (plus up to 3 of the agent's own `<Agent>/Quotes/<Sub>` subpages), read through the MediaWiki parse API (`sounder-content::wiki`), cached 30 minutes, and imported on request from `static.wikia.nocookie.net/valorant/` only (`app_core::voice_lines`, ≤2 downloads at a time, cancellable, duplicates skipped by source URL) | Personal use; Sounder never hosts the audio. Accurate as of 2026-12 |
| Hotkeys | global hotkeys + mouse buttons | tauri-plugin-global-shortcut, plus a WH_MOUSE_LL hook for Mouse4/Mouse5. Double-tap and chords are built on press/release events | |

## Threading

* **Audio threads:** run inside cpal callbacks (WASAPI event-driven) and register with MMCSS "Pro Audio".
* **Engine worker:** builds chains, drops garbage, restarts devices.
* **Tauri async runtime (tokio):** runs the deck server, content downloads and the event pumps (engine events → UI and deck, meters at 20 Hz).
* **Library:** a SQLite connection behind a mutex. Calls take milliseconds and are made from command handlers or `spawn_blocking`.
* **Foreground watcher:** polls `foreground_process_name()` every 1 s and switches profiles.

## Testing

* `cargo test --workspace` runs unit tests in every crate. The engine graph is tested without devices, and the server tests use a real TLS client.
* `cd desktop && bun test` runs UI unit tests against the mock backend.
* `cd android && ./gradlew test` runs JVM unit tests (protocol codec, pairing URI parsing, client state machine).
* Windows-only code (`sounder-platform`, cpal WASAPI) is type-checked from macOS with
  `cargo check --target x86_64-pc-windows-msvc -p sounder-platform -p sounder-engine`, and is built and tested in CI on `windows-latest`.
