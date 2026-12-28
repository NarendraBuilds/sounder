# Sounder — Product Requirements Document

**A real-time voice changer and soundboard for Windows, with an Android "deck" remote**

| Field | Value |
|---|---|
| Document status | Draft v1.0 |
| Date | 2026-12-28 |
| Platforms | Windows 10 (22H2+) / Windows 11 (x64) desktop app; Android 9+ companion app |
| Primary use case | In-game voice chat (Valorant first; also CS2, Apex, Fortnite, Overwatch 2, Discord, Steam, etc.) |

---

## 1. Summary

Sounder is a Windows desktop app that sits between your physical microphone and any voice-chat application. It has three jobs:

1. **Voice transformation (real-time).** It processes your mic live into a different voice (female, male, child, deep bass, robot, radio, demon, and AI voice models) while keeping latency low enough for competitive play.
2. **Soundboard.** It plays clips from a local library (meme sounds, Valorant voice lines, SFX, music stings) into the same virtual microphone, so teammates hear them mixed with your voice.
3. **Remote triggering.** You can trigger favorite clips with global hotkeys/macros, or from an **Android companion app** that works like a Stream Deck: a grid of your library, where tapping a tile plays the clip on the PC instantly over the local network.

---

## 2. Problem statement

- Existing tools (Voicemod, Clownfish, VoiceMeeter + Soundpad, Resanance) each do part of this. Users end up running 2–3 apps, one or more virtual cables, and fragile routing.
- Hotkeys collide with game binds, and alt-tabbing mid-round to find a sound isn't practical.
- Hardware Stream Decks cost money. Most gamers already have an Android phone next to their keyboard.
- Meme libraries are scattered across Myinstants, TikTok, YouTube, and wikis. Clips come in at wildly different loudness, and a lot of them are "ear-rape" loud, which gets you muted or reported.
- Valorant voice chat defaults to push-to-talk, so naive soundboards play clips that nobody hears.

---

## 3. Goals and non-goals

### 3.1 Goals
| # | Goal | Measure |
|---|---|---|
| G1 | One app replaces voice changer + soundboard + virtual cable setup | Under 3 minutes from install to first sound heard in Discord or Valorant |
| G2 | Low latency voice FX | DSP presets ≤ 20 ms added latency; AI voices ≤ 150 ms (on GPU) |
| G3 | Instant triggering | Hotkey-to-audio ≤ 30 ms; Android tap-to-audio ≤ 80 ms on the same Wi-Fi |
| G4 | A library that's safe for teammates | All clips loudness-normalized; hard limiter on the output |
| G5 | Organized, discoverable meme library | Users find a clip in ≤ 3 interactions using filters and search |
| G6 | Anti-cheat friendly | No game memory access, no DLL injection, no game input simulation by default |

### 3.2 Non-goals (v1)
- macOS/Linux desktop builds.
- iOS companion app (planned for v2).
- Hosting or redistributing copyrighted clips on our own servers (see §11 Legal).
- Voice cloning of real, identifiable people without consent.
- Any feature that reads game state from memory or automates gameplay.

---

## 4. Target users and personas

| Persona | Description | Key needs |
|---|---|---|
| **"Comms Clown"**, casual Valorant/CS2 player | Plays with a 5-stack of friends and wants laughs | Big meme library, favorites, phone deck |
| **Streamer / content creator** | Streams on Twitch/YouTube with OBS | Separate stream and game output, hotkeys, Stream Deck support |
| **Privacy-minded player** | Doesn't want to reveal their real voice in solo queue | Natural-sounding gender/age voice, always-on, low CPU |
| **Discord community host** | Runs game nights and Among-Us-style sessions | Soundboard in Discord, queueing, volume control |

---

## 5. User stories (MVP unless noted)

1. As a player, I pick "Female (natural)" and my teammates hear a convincing female voice with under 50 ms delay.
2. As a player, I press `Ctrl+Num1` mid-round and teammates hear "vine boom". I also hear it in my headphones.
3. As a player, I star 12 clips as favorites, and they show up on my phone's deck grid automatically.
4. As a player, I open the Android app, scan a QR code once, and from then on it reconnects automatically whenever I'm on home Wi-Fi.
5. As a player, I filter the library by **Valorant → Agent: Jett → Type: Ultimate** and find "Watch this!".
6. As a player, I filter **Memes → Reaction → Short (<2s)** to find quick reactions.
7. As a player, I paste a YouTube/TikTok/Myinstants link, trim it, and it's added to the library already normalized.
8. As a player, I keep Valorant on open mic. Sounder's own push-to-talk key gates my voice, but soundboard clips always go through.
9. As a streamer, my stream hears the voice FX and clips, and I can choose whether the stream hears my unprocessed voice. (v1.1)
10. As a player, I press one "panic" key that stops all sounds and bypasses all FX instantly.

---

## 6. Functional requirements

### 6.1 Audio routing and the virtual microphone

**FR-1.1 Virtual audio device.** Sounder exposes a virtual input device called **"Sounder Virtual Mic"**. The user selects it as the microphone in Valorant, Discord, and other apps.

- **MVP:** Bundle or guide installation of an existing signed virtual cable driver: **VB-Audio Virtual Cable** (requires a redistribution license from VB-Audio) or a compatible alternative. Detect it and configure it automatically.
- **v1.1:** Ship our own kernel-mode virtual audio driver, based on Microsoft's **SysVAD** sample, signed through Microsoft Partner Center attestation signing (EV certificate required). This removes the third-party dependency and lets us name the device "Sounder Virtual Mic".

**FR-1.2 Signal graph.**

```
 Physical Mic ──► Noise Suppression ──► Mic Gate (PTT/VAD) ──► Voice FX Chain ─┐
                                                                               ├─► Mixer ─► Limiter ─► Sounder Virtual Mic ─► Valorant / Discord
 Soundboard Players (N voices) ──► Per-clip gain ──► Loudness-normalized ──────┘     │
                                                                                     └─► Monitor Out (headphones, adjustable volume)
```

**FR-1.3 Monitoring.** The user can hear clips, and optionally their processed voice, through their headphones. Monitor volume is independent of the output volume.

**FR-1.4 Mic ducking.** Optionally lower mic volume by X dB while a clip plays.

**FR-1.5 Output limiter.** A brick-wall limiter at −1 dBTP on the virtual mic output is **always on**. An "Allow loud clips" setting raises the ceiling but never removes the limiter.

**FR-1.6 Audio APIs.** Use WASAPI shared mode with event-driven, low-latency buffers (`IAudioClient3` at 10 ms or less where supported). Fall back to standard 10 ms periods. Sample rate is 48 kHz internally.

**FR-1.7 Device hot-plug.** Survive headset unplug/replug and default-device changes without restarting.

### 6.2 Voice transformation

**FR-2.1 DSP presets (CPU, ≤ 20 ms).** Each preset is a chain of effects:

| Preset | Technique |
|---|---|
| Female (natural) | Pitch +4 to +6 semitones **plus formant shift** of about +15%. Without the formant shift, it sounds like a chipmunk. |
| Male / Deep | Pitch −3 to −5 st, formant −10%, low-shelf boost |
| Child | Pitch +7 to +9 st, formant +25%, high-pass at 150 Hz |
| Bass / Earthquake | Pitch −8 st, sub-harmonic synth, saturation, compressor |
| Robot | Ring modulator + vocoder + bitcrush |
| Radio / Walkie-talkie | Band-pass 300–3400 Hz, distortion, squelch on PTT release |
| Demon | Pitch −12 st blended with dry signal, reverb, distortion |
| Helium / Chipmunk | Pitch +12 st, no formant correction |
| Alien / Echo / Cave / Stadium | Modulation, delay, and convolution reverb with bundled IRs |
| Custom | User-built chain from the effect blocks |

**Effect blocks:** pitch shift, formant shift, EQ (parametric, 8 bands), compressor, gate, distortion/saturation, bitcrush, chorus, flanger, delay, reverb (algorithmic and convolution), ring mod, vocoder, auto-tune (scale-snapped pitch correction).

**Libraries:**
- Pitch and formant: **Rubber Band Library** (commercial license, since its default license is GPL), or an in-house WSOLA/PSOLA with LPC-based formant shifting.
- Noise suppression: **RNNoise** (BSD) or **DeepFilterNet** (MIT/Apache).

**FR-2.2 AI voices (v1.1, GPU recommended).**
- Real-time voice conversion with **RVC (Retrieval-based Voice Conversion)** models exported to **ONNX**, run via **ONNX Runtime + DirectML** (works on NVIDIA, AMD, and Intel GPUs).
- Target latency is 100–150 ms, with a configurable block size so users can trade quality against latency.
- Bundled voices are original voices trained on consented, licensed datasets only.
- Users can import their own `.onnx`/`.pth` models. They must confirm they hold rights to the model, and models imitating real people are flagged in the UI.
- Falls back to DSP presets automatically if the GPU is busy and the real-time factor drops below 1.0.

**FR-2.3 Controls.**
- Global toggle hotkey for voice FX on/off.
- Per-preset hotkeys.
- A "Hear myself" toggle.
- A live A/B button that compares dry and processed audio.

**FR-2.4 Resource budget.**
- DSP mode: under 3% CPU on a 6-core Ryzen 5 / i5.
- AI mode: under 15% GPU on an RTX 3060, so the game keeps its frame rate. **Revised 2026-12-28:** published RVC benchmarks show 20–30% GPU utilisation even on an RTX 4090D, so this budget is not realistic at ≤ 150 ms. The v1.1 target is ≤ 50% GPU time on an RTX 3070 Ti Laptop with the game's FPS capped, plus automatic fallback to DSP when a block overruns (see Appendix C).

### 6.3 Soundboard and playback engine

**FR-3.1 Formats.** MP3, WAV, OGG/Opus, FLAC, M4A/AAC, WEBM (audio track). Decoding uses **FFmpeg** (LGPL build) or Media Foundation.

**FR-3.2 Import pipeline.**
1. **Sources:** file drag-and-drop, folder import, or "import from URL" (§7.3).
2. **Processing:**
   - Auto-trim silence at both ends.
   - Optional manual trim using a waveform editor.
   - Fade in/out (5–50 ms).
   - **Loudness normalization to −16 LUFS integrated, −1 dBTP** (EBU R128 / ITU-R BS.1770).
3. **Storage:** clips are transcoded to Opus 48 kHz and stored in the library folder, with the original kept optionally.
4. **Metadata:** the user is prompted for tags and a category. Suggestions come from the source and filename.

**FR-3.3 Playback modes (per clip):**
- **Play/Restart.** Pressing again restarts the clip.
- **Play/Stop.** Pressing again stops it.
- **Hold-to-play.** The clip plays only while the key is held.
- **Loop.**
- **Overlap policy:** allow overlap (polyphony up to 8), stop other clips, or queue.

**FR-3.4 Per-clip settings.** Volume (−24 to +6 dB), playback speed, pitch, start/end points, color, emoji/icon, and an "apply my current voice FX to this clip" toggle.

**FR-3.5 Global controls.** Stop all, master soundboard volume, and a mute-soundboard toggle.

**FR-3.6 Push-to-talk strategy (critical for Valorant).**
- **Recommended mode, "Sounder PTT":** The user sets Valorant/Discord voice activation to **Open Mic**. Sounder's own PTT hotkey gates only the physical mic. Clips always transmit. This needs **no keystroke simulation into the game**.
- **Alternative mode, "Game PTT passthrough":** The user keeps the game's PTT. Sounder shows a warning that clips are only heard while the user holds the game's PTT key.
- **Disabled by default and behind a warning, "Auto-press PTT":** Sounder simulates the game's PTT key via `SendInput` while a clip plays. This is documented as possibly conflicting with game rules or anti-cheat. Not offered for Valorant profiles.

**FR-3.7 Recents and history.** The last 50 played clips, plus a "most played" view.

### 6.4 Library, favorites, and filters

**FR-4.1 Library views:**
- Grid view (tiles with an icon/emoji and color).
- List view (columns: name, category, duration, tags, plays, source, license).
- Folder/collection view.

**FR-4.2 Favorites.**
- Star any clip.
- Favorites can be ordered by drag-and-drop.
- Favorites sync to the Android deck as the default page.

**FR-4.3 Collections / pages.** User-defined collections, for example "Valorant Comms", "Sad Hours", or "Clutch Moments". Each collection can become a deck page on Android.

**FR-4.4 Search.** Fuzzy search over name, tags, transcript, and source. Optional offline transcription via **whisper.cpp** makes spoken content searchable, so a search for "emotional damage" finds the clip even if it was named `clip_034.mp3`.

**FR-4.5 Dedicated filters.** Filters stack (AND across facets, OR within a facet):

| Facet | Values |
|---|---|
| **Category** | Memes, Valorant, Gaming (other), SFX, Music Stings, Movie/TV, Anime, Custom |
| **Meme type** | See §8.1 |
| **Valorant agent** | All 25+ agents, plus announcer and system/UI sounds |
| **Valorant line type** | See §8.2 |
| **Mood** | Hype, Funny, Sad, Rage, Wholesome, Cringe, Scary, Sarcastic, Toxic-lite |
| **Length** | Micro (<1s), Short (1–3s), Medium (3–8s), Long (>8s) |
| **Loudness profile** | Normal, Loud/Bass-boosted, Ear-rape (hidden unless enabled) |
| **Language/Region** | English, Hindi, Tamil, Telugu, Spanish, Portuguese (BR), Japanese, Korean, Arabic, Turkish, Russian, Filipino, other |
| **Era / Trend** | Trending now (last 30 days), 2020s, Vine era (2013–2017), Classic/Evergreen |
| **Source** | Myinstants, Freesound, TikTok, YouTube, Valorant Wiki, Local file, etc. |
| **License** | CC0, CC-BY, CC-BY-NC, Personal-use import, Unknown |
| **Content safety** | Clean, Mild language, Explicit/NSFW (hidden by default) |
| **Status** | Favorite, Has hotkey, On deck, Recently added, Never played |

**FR-4.6 Smart collections.** Saved filter queries that update automatically, for example "Trending + Short + Clean".

**FR-4.7 Backup.**
- Export/import the library as a `.sounderpack`: a ZIP of Opus files plus a `manifest.json` with metadata, tags, and hotkeys.
- Optional sync of the library folder to OneDrive or Google Drive (v1.2).

### 6.5 Macros and hotkeys

**FR-5.1 Global hotkeys.**
- Registered via `RegisterHotKey`, falling back to a `WH_KEYBOARD_LL` low-level hook for keys that `RegisterHotKey` can't bind, such as single keys or numpad keys with NumLock off.
- Must work while a fullscreen or borderless game has focus.

**FR-5.2 Supported triggers:**
- Key combos, for example `Ctrl+Alt+1`.
- Single keys, with a warning about game conflicts.
- Numpad keys.
- Mouse side buttons (XButton1/2).
- **Chords**, for example `F13` then `1`, which gives one "leader" key many clips.
- Double-tap.
- Hold.
- Game controller buttons via XInput.
- MIDI controllers (v1.1).

**FR-5.3 Macro actions.** A macro is a sequence of these:
- Play clip
- Play random clip from a collection
- Stop all
- Switch voice preset
- Toggle FX
- Change soundboard volume
- Wait N ms
- Switch deck page

For example, the macro "Clutch combo" plays the "Ace" announcer, waits 1.5 s, then plays a random clip from "Hype".

**FR-5.4 Conflict detection.**
- Warns if a hotkey is already bound in the active game profile. Common Valorant default binds ship as a known list: WASD, Q/E/C/X, B, Z, Tab, T, Y, V, and others.
- Warns about common OS hotkeys.

**FR-5.5 Game profiles.**
- Auto-detect the foreground game executable, for example `VALORANT-Win64-Shipping.exe` or `cs2.exe`.
- Switch hotkey sets, voice preset, and deck page automatically per profile.
- Profiles are detected only from the process name. No process memory is read.

**FR-5.6 Panic key.** One key that stops all clips, bypasses voice FX, and mutes the soundboard. It has the highest priority and can't be overridden.

### 6.6 Android companion ("Sounder Deck")

**FR-6.1 Pairing.**
- The desktop app shows a QR code containing the host IP, port, a one-time pairing token, and the server's public-key fingerprint.
- The Android app scans it and stores a long-lived device credential.
- Manual IP/code entry is the fallback.

**FR-6.2 Discovery.**
- The desktop advertises `_sounder._tcp` over **mDNS/DNS-SD**. Android discovers it via `NsdManager`.
- Paired devices reconnect automatically when on the same network.

**FR-6.3 Transport.**
- **WebSocket over TLS**, using a self-signed certificate pinned during pairing, on LAN only by default.
- Tap commands are small JSON messages: `{"op":"play","clipId":"…","ts":…}`.
- Target round trip is under 50 ms on Wi-Fi.
- Optional fallback is USB via `adb reverse` (Developer mode) for zero-Wi-Fi setups.
- Remote access over the internet is out of scope for v1. In v2 it could go through Tailscale or a relay.

**FR-6.4 Deck UI (Jetpack Compose).**
- A grid of tiles showing icon/emoji, color, and name. The grid size is configurable: 3×4, 4×5, or 5×6 on tablets.
- **Pages**, swiped horizontally: Favorites (default), collections, and Valorant per-agent pages.
- A tile shows a playing state with a progress ring. Tapping again acts according to the clip's playback mode.
- **Long-press** a tile for quick actions: volume, loop, preview on phone, add or remove favorite.
- Persistent bottom bar:
  - **Stop all**
  - Voice preset switcher
  - FX on/off
  - Mic mute
  - Soundboard volume slider
- **Browse tab:** the full library with the same filter facets as desktop (§4.5) and search.
- **Haptic feedback** on tap.
- **Landscape lock** and **keep-screen-on** options, so the phone can sit on a stand like a Stream Deck.
- Dark mode and an AMOLED black theme.

**FR-6.5 Sync.**
- The desktop pushes library metadata and thumbnails (icons, colors) to the phone.
- Audio files are **not** transferred by default, since audio plays on the PC. "Preview on phone" streams the clip on demand.
- Changes on either side (favorites, ordering) sync in real time.

**FR-6.6 Multi-device.** Up to 4 paired controllers at once, for example a phone and a tablet.

**FR-6.7 Optional integrations (v1.1).**
- **Elgato Stream Deck plugin**, using the same WebSocket API.
- **Web deck**, a PWA served by the desktop app so any browser on the LAN can act as a deck. This also covers iOS users before a native app exists.

### 6.7 Discovery and content ("Explore" tab)

**FR-7.1** An Explore tab with curated feeds per source (§7). Each item shows its license and a source link.

**FR-7.2** One-click "Add to library" runs the import pipeline (§6.3 FR-3.2).

**FR-7.3 Import from URL.**
- Uses **yt-dlp** for YouTube, TikTok, Instagram, Reddit, and X. Direct MP3 links are downloaded directly.
- Before downloading, the user must confirm that the clip is for personal use and that they have the right to use it.
- The yt-dlp binary is updated automatically, because site extractors break often.

**FR-7.4 Trending feed.**
- A curated "Trending this week" list, maintained by us as **metadata and links only**: title, source URL, tags, and trend period.
- The feed is fetched from our CDN as JSON. We don't host third-party copyrighted audio.

**FR-7.5 Community packs (v1.2).** Users share `.sounderpack` metadata. Only CC-licensed or original audio may be uploaded to our hosting, with moderation and DMCA handling.

---

## 7. Content sources

> Availability, APIs, and terms change often. Verify each before implementation and record the date checked in `sources.yaml`. **Sources are classed by integration mode:** *API* (official programmatic access), *Link-out/URL import* (the user imports content for personal use), or *Reference* (used only for curation and discovery).

### 7.1 Trending meme audio

| Source | URL | What it's good for | Integration mode | Notes |
|---|---|---|---|---|
| **Myinstants** | https://www.myinstants.com | The biggest meme soundboard: classic buttons (vine boom, bruh, airhorn, "emotional damage") and a per-country trending list | Link-out / URL import | No official public API. Don't bulk-scrape. Users import individual buttons. Content is user-uploaded and its copyright is unclear. |
| **101 Soundboards** | https://www.101soundboards.com | Meme, TV, game, and celebrity soundboards, well categorized | Link-out / URL import | Check ToS. Many boards are TTS-generated. |
| **Voicy** | https://www.voicy.network | Meme clips and short sound bites with search | Link-out / URL import | Commercial site. Personal import only. |
| **Blerp** | https://blerp.com | Short meme clips popular with Twitch/Discord soundboards | Link-out / URL import | Partner API may exist; contact for licensing. |
| **Voicemod Tuna** | https://tuna.voicemod.net | Large catalog of meme sounds made for soundboards | Reference / URL import | Competitor platform. Respect its ToS. |
| **TikTok Creative Center – Trending Songs & Sounds** | https://ads.tiktok.com/business/creativecenter/inspiration/popular/music | The **authoritative "what's trending now"** signal, by country and over 7, 30, or 120 days | Reference (trend signal) + URL import | Use it to curate the weekly trending feed. Audio is mostly copyrighted music. |
| **TikTok sound pages** | `https://www.tiktok.com/music/<name>-<id>` | Viral original sounds | URL import (yt-dlp) | Personal use. |
| **YouTube – meme sound effect channels and Shorts** | https://www.youtube.com (search "meme sound effects 2026", "sound effect no copyright") | Huge breadth, including HD versions of classics | URL import (yt-dlp) | YouTube ToS restricts downloading. Show a warning. |
| **Instagram Reels audio** | https://www.instagram.com/reels/audio/<id> | Trending Reels audio, strong for Indian/regional memes | URL import (yt-dlp) | Personal use. |
| **Reddit – r/MemeSounds, r/soundboard, r/youtubehaiku** | https://www.reddit.com/r/MemeSounds | Community-surfaced new sounds | Reference + URL import | Reddit Data API terms apply if automated. |
| **Know Your Meme** | https://knowyourmeme.com | Context, origin, and date for each meme. Used to tag "Era" and descriptions. | Reference only | Don't pull audio. |
| **Freesound** | https://freesound.org · API: https://freesound.org/docs/api/ | CC0/CC-BY SFX: whoosh, ding, fart, crowd cheer, sad trombone recreations | **Official API** (token/OAuth2) | **Primary legal source for the bundled starter pack.** Store the license and attribution for each clip. |
| **Pixabay Sound Effects** | https://pixabay.com/sound-effects/ | Royalty-free SFX and short music stings, including many "meme-style" recreations | Link-out / manual curation | Pixabay Content License allows use without attribution. Check the current API coverage for audio. |
| **Zapsplat** | https://www.zapsplat.com | Pro SFX library | Manual curation (license required) | Free tier requires attribution. |
| **BBC Sound Effects** | https://sound-effects.bbcrewind.co.uk | 30k+ archival SFX | Personal/educational (RemArc license) | Not for commercial bundling. |
| **YouTube Audio Library** | https://studio.youtube.com (Audio Library) | Free music and SFX | Manual curation | License terms apply per track. |

### 7.2 Valorant voice lines and game audio

| Source | URL | What it's good for | Integration mode | Notes |
|---|---|---|---|---|
| **Valorant Wiki (Fandom) – Voice Lines pages** | https://valorant.fandom.com/wiki/Category:Voice_lines (per agent: `https://valorant.fandom.com/wiki/<Agent>/Quotes`) | **The most complete per-agent voice line archive**: ability callouts, ultimates, kills, spike, match start/end, agent-to-agent interactions, with transcripts | Reference + per-clip URL import | Audio is © Riot Games. Use the transcripts to auto-tag line type. |
| **valorant-api.com** (unofficial, community) | https://valorant-api.com · `GET https://valorant-api.com/v1/agents?isPlayableCharacter=true` | JSON metadata for agents, roles, abilities, and icons, including each agent's **`voiceLine` media list** (the select-screen line) | **API** (unofficial) | Good for agent icons and portraits on deck tiles and agent filter metadata. Not affiliated with Riot. |
| **Riot Developer Portal** | https://developer.riotgames.com | Official API (match data, content endpoints) | Official API | Doesn't serve voice audio. Useful for an agent and content list (`val/content/v1/contents`). |
| **Riot "Legal Jibber Jabber" (fan content policy)** | https://www.riotgames.com/en/legal | Rules for using Riot IP in **free, non-commercial** fan projects | Policy reference | **Must read.** It governs whether and how Valorant audio can be bundled. Monetized apps can't use Riot assets without permission. |
| **The Sounds Resource / game audio archives** | https://www.sounds-resource.com (search VALORANT) | Ripped game SFX: spike plant/defuse, ace, round win/loss, ability SFX | Reference / URL import | Ripped assets © Riot. Personal use only. |
| **YouTube – "All [Agent] voice lines" compilations** | https://www.youtube.com (e.g. "Jett all voice lines Valorant") | All lines per agent, including **localized VO** (JP, KR, BR, etc.) | URL import + trim | Use the waveform trimmer to cut single lines. |
| **Valorant official YouTube / Agent trailers** | https://www.youtube.com/@VALORANT | Trailer lines and cinematic music stings | URL import | © Riot. |
| **Local game files** | `C:\Riot Games\VALORANT\live\ShooterGame\Content\Paks` | Every in-game line (Wwise `.wem` inside UE `.pak`) | **Not supported** | Extracting game files may violate the Riot ToS and is risky with Vanguard. Sounder won't touch game directories. |

**Valorant content plan:**
- The app ships an **empty Valorant section** with full metadata scaffolding: the agent list, icons from valorant-api.com, and the line-type taxonomy.
- An **"Add Valorant lines" wizard** walks users through importing from the sources above for personal use.
- If we pursue monetization, we must get written permission from Riot before bundling any Riot audio.

### 7.3 Source governance
- **`sources.yaml`** registry. Each entry records: name, URL, integration mode, license class, ToS URL, last-verified date, and an enabled/disabled flag. This lets us switch off any source remotely if its terms change.
- **Per-clip provenance.** Each clip stores: source URL, import date, license, and attribution string. "Credits" in the UI shows all CC-BY attributions.
- **No server-side rehosting** of third-party audio.

---

## 8. Taxonomy and dedicated filters

### 8.1 Meme type (primary meme facet)

Each clip can have multiple meme types. Examples show what belongs where.

| Meme type | Description | Example clips |
|---|---|---|
| **Reaction / Impact** | Punctuation sounds for a moment | Vine boom, "bruh", metal pipe falling, taco bell bong, "huh?" cat, Windows XP error |
| **Fail / Sad** | Something went wrong | Sad violin, "oh no no no laugh", Curb Your Enthusiasm theme, Price-is-Right fail horn, "moye moye" |
| **Hype / Victory** | Clutch, ace, flex | MLG airhorn, "Let's gooo", "Oh my god" (Wow), "Sheesh", Mission Passed jingle |
| **Taunt / Roast** | Light trash talk *(see the comms etiquette in §11.3)* | "Emotional damage", "You're not that guy", "Get good", "Skill issue" |
| **Suspense / Tension** | Building drama | Inception "BWAAA", Among Us drip, "Jeopardy think music", dramatic chipmunk |
| **Confusion / Absurd** | Non-sequiturs | "Why are you running", "What the dog doin'", "Bing chilling", sneaky snitch |
| **Wholesome / Cute** | Positive vibes | Anime "uwu", "Yay" kids cheer, "Aww" audience |
| **Scare / Jump** | Short loud surprises (always limited) | Jumpscare scream, FNAF scream, "Boo" |
| **Bass-boosted / Distorted** | Intentionally loud meme versions | Bass-boosted "Bruh", ear-rape Mario (hidden unless enabled) |
| **Music sting / Edit audio** | Short music used in edits | Phonk drop, "Sigma" Skibidi music, Rizz music, "Metamorphosis" phonk, Thomas the Tank earrape |
| **Movie / TV quote** | Recognizable lines | "I am inevitable", "Why so serious?", "To be continued" (JoJo), "Here's Johnny" |
| **Anime** | Anime-specific lines and SFX | "Nani?!", "Omae wa mou shindeiru", Naruto sad theme, "Ara ara", "Yare yare daze" |
| **Gaming (non-Valorant)** | Other game sounds | Minecraft oof, Mario coin, CS "Terrorists win", Roblox "oof", GTA "Wasted", Zelda item get |
| **Regional / Desi** | India-specific trends | "Bhai kya kar raha hai tu", "Moye moye", "Ye kya hua", "Rasode mein kaun tha", "Jor jor se bolke", "Kya karu main mar jaau" |
| **Regional / Other** | LATAM, BR, PH, Arabic, Turkish, etc. | Brazilian "Que isso", Spanish "Ay, no", Filipino trends |
| **TTS / Brainrot** | TikTok TTS and Gen-Alpha slang | "Skibidi", "Ohio", "Fanum tax", "Gyatt", TikTok TTS lady |
| **Vine classic** | 2013–2017 vine audio | "Road work ahead", "What are those", "Hey Becky", "Ah shit, here we go again" |

> The example clip names are for taxonomy definition only. They are **not** a commitment to bundle these clips (see §11).

### 8.2 Valorant line type (Valorant facet)

| Line type | Description | Example (agent) |
|---|---|---|
| **Ultimate** | Ult activation lines | "Watch this!" (Jett), "Joke's over, you're dead!" (Raze), "I am the hunter" (Sova), "Open up the sky" (Brimstone) |
| **Ultimate – Enemy** | What the enemy team hears | Different lines per agent |
| **Ability callout** | Flash, smoke, wall, and other callouts | "Flashing out!" (Phoenix), "Fire in the hole" |
| **Kill / Multi-kill** | First blood, double, triple, quad | Agent-specific kill lines |
| **Ace / Clutch** | Ace and clutch situations | Announcer "ACE", "Clutch!" |
| **Spike** | Plant, defuse, spike-down callouts | "Spike planted", "Spike is down", "Defusing" |
| **Round start / Buy phase** | Pre-round banter | Agent pre-round lines |
| **Agent interaction** | Lines that trigger when two specific agents are on the same team | Jett × Sage, Reyna × Phoenix, Fade × Sova |
| **Match start / Victory / Defeat** | End-of-match lines | "Victory", "Defeat", MVP lines |
| **Select / Lock-in** | Agent-select quote (from valorant-api.com `voiceLine`) | "Let's go!" |
| **Announcer & System** | Non-agent game voice | "Last round", "Match point", "Switching sides", "Overtime" |
| **SFX (non-voice)** | Game sound effects | Spike beeps, Operator shot, Vandal tap, footsteps, knife, Ult-ready chime |
| **Localized VO** | Same lines in another language | JP/KR/BR/ES voice packs, as a language sub-facet |

Additional Valorant facets:
- **Agent:** Astra, Breach, Brimstone, Chamber, Clove, Cypher, Deadlock, Fade, Gekko, Harbor, Iso, Jett, KAY/O, Killjoy, Neon, Omen, Phoenix, Raze, Reyna, Sage, Skye, Sova, Tejo, Viper, Vyse, Waylay, Yoru, and any agents released later.
  - The list is synced from valorant-api.com so new agents appear automatically.
- **Role:** Duelist, Initiator, Controller, Sentinel. This comes from the agent metadata.
- **Language:** English plus each localized VO.

> ⚠️ **Fair-play flag:** Some Valorant SFX can mislead teammates or opponents, for example fake spike-plant beeps, fake footsteps, or fake "Spike planted" announcer lines. Tag them **`gameplay-misleading`** and hide them from the in-game deck by default. They should work only in non-Valorant profiles or with explicit opt-in, to avoid griefing reports (§11.3).

### 8.3 Auto-tagging
1. Filename and source-title heuristics.
2. whisper.cpp transcription, matched against a keyword dictionary, for example "spike" → Valorant/Spike and "bruh" → Reaction.
3. Duration and loudness measured during import, which fill in the Length and Loudness facets.
4. Optional on-device audio classifier (YAMNet via ONNX) for SFX vs. speech vs. music. (v1.1)

---

## 9. Non-functional requirements

| Area | Requirement |
|---|---|
| **Latency** | Mic → virtual mic: ≤ 20 ms (DSP), ≤ 150 ms (AI). Hotkey → audio: ≤ 30 ms. Android tap → audio: ≤ 80 ms p95 on 5 GHz Wi-Fi. *Note:* the ≤ 20 ms DSP figure is the latency Sounder's own processing adds (≤ 25 ms for formant presets). End-to-end latency from mic to the game's capture is typically **30–50 ms** with standard 10 ms WASAPI shared-mode periods, because cpal does not use `IAudioClient3`. Reaching 20 ms end to end needs a direct `IAudioClient3` minimum-period path (post-v1.0). |
| **Performance** | Idle under 1% CPU and under 150 MB RAM for the audio core. The Tauri/WebView2 UI adds about 100–200 MB, so the whole app should idle **under 300 MB**. Never runs on the game's main thread. Audio thread runs at MMCSS "Pro Audio" priority. |
| **Reliability** | Audio engine runs in a separate process from the UI, so a UI crash doesn't kill audio. Restarts automatically within 2 s. |
| **Anti-cheat compatibility** | No injection, overlays hooked into the game, memory reads, or files in game directories. Signed binaries (EV code signing). Process-name detection only. Test regularly against Riot Vanguard, EAC, BattlEye, and FACEIT. |
| **Security** | LAN API: TLS with a pinned certificate, a per-device token, and rate limiting. API is disabled while no devices are paired. Firewall rule allows the private network profile only. Windows 11 marks newly joined Wi-Fi networks as **Public**, so the deck pairing screen must detect a Public profile and offer to switch the network to Private. |
| **Privacy** | Mic audio never leaves the PC. Telemetry is opt-in, anonymous, and excludes clip names and audio. Transcription and AI run locally. |
| **Accessibility** | Keyboard-navigable desktop UI. Screen-reader labels (UIA / TalkBack). Large-tile mode on Android. Color is never the only status indicator. |
| **Localization** | English at launch. Hindi, Spanish, PT-BR, and JP in v1.1. |
| **Updates** | Auto-update with delta patches. The yt-dlp binary updates separately. |
| **Storage** | Opus storage averages about 20 KB per second of audio, so 1,000 clips of about 3 s each take roughly 60 MB. |

---

## 10. Technical architecture

### 10.1 Desktop (Windows)

| Layer | Recommended choice | Rationale |
|---|---|---|
| UI shell | **Tauri 2** (Rust + WebView2, React/TypeScript UI). The alternative is **WinUI 3 / .NET 8**. | Small footprint (about 10 MB). Rust core shares naturally with the audio engine. The web UI is reusable for the PWA web deck. |
| Audio engine | **Rust** service using `wasapi`/`cpal` crates, or **C++** with JUCE (commercial license) | Real-time safe: no allocations in the callback, and lock-free ring buffers (`rtrb`). |
| DSP | Rubber Band (pitch/formant), custom biquads, Freeverb/convolution, RNNoise/DeepFilterNet | |
| AI voice | ONNX Runtime + DirectML, RVC v2 models, sidecar process | Isolates GPU crashes. |
| Decoding | Symphonia (Rust), or FFmpeg (LGPL) for exotic formats | |
| Loudness | `ebur128` crate | Standards compliant. |
| Transcription | whisper.cpp (`tiny`/`base` model, CPU) | Offline search. |
| Hotkeys | `RegisterHotKey`, `WH_KEYBOARD_LL`, Raw Input for mouse, XInput for controllers | |
| Storage | SQLite (library, tags, hotkeys, FTS5 for search) + `%APPDATA%\Sounder\library\*.opus` | |
| LAN server | Rust `axum` + `tokio-tungstenite` (WSS), `mdns-sd` crate | |
| Virtual mic | MVP: VB-Cable (licensed). v1.1: custom SysVAD-based driver, attestation-signed | |
| Installer | MSIX or WiX MSI, with a driver install step that requires admin | |

**Process model:**

```
sounder-ui.exe (Tauri)  ◄─ IPC (named pipe) ─►  sounder-audio.exe (RT engine, MMCSS)
        │                                              │
        └──── sounder-server (in audio proc) ◄── WSS ──┤◄── Android Deck / Web Deck / Stream Deck plugin
                                                       └──► sounder-ai.exe (ONNX/DirectML, optional)
```

### 10.2 Android ("Sounder Deck")

| Concern | Choice |
|---|---|
| Language/UI | Kotlin + Jetpack Compose, Material 3 |
| Networking | OkHttp WebSocket, with cert pinning from the QR code |
| Discovery | `NsdManager` (mDNS) |
| QR | CameraX + ML Kit Barcode |
| Local cache | Room (metadata), Coil (icons) |
| Min SDK | 28 (Android 9) |
| Distribution | Google Play + direct APK |

### 10.3 Control API (WebSocket, JSON)

```jsonc
// client → server
{ "op": "hello", "deviceId": "...", "token": "...", "proto": 1 }
{ "op": "play", "clipId": "c_8f2a", "mode": "default" }
{ "op": "stop", "clipId": "c_8f2a" }     // or { "op": "stopAll" }
{ "op": "setPreset", "presetId": "female_natural" }
{ "op": "setFx", "enabled": true }
{ "op": "setVolume", "target": "soundboard", "db": -6 }
{ "op": "toggleFavorite", "clipId": "c_8f2a" }
{ "op": "query", "filter": { "category": ["valorant"], "agent": ["jett"], "lineType": ["ultimate"] }, "page": 0 }

// server → client
{ "ev": "library.snapshot", "version": 412, "clips": [...], "collections": [...] }
{ "ev": "library.delta", "version": 413, "upserts": [...], "deletes": [...] }
{ "ev": "playback", "clipId": "c_8f2a", "state": "playing", "posMs": 0, "durMs": 1800 }
{ "ev": "state", "fx": true, "preset": "female_natural", "micMuted": false }
```

### 10.4 Data model (SQLite, core tables)

```
clips(id, name, file_path, duration_ms, lufs, peak_dbtp, created_at, play_count, last_played_at,
      volume_db, speed, pitch_st, start_ms, end_ms, playback_mode, overlap_policy, color, emoji,
      apply_voice_fx, is_favorite, favorite_order, content_rating, transcript)
clip_tags(clip_id, facet, value)              -- facet ∈ {category, meme_type, mood, agent, line_type, language, era, ...}
clip_provenance(clip_id, source_id, source_url, license, attribution, imported_at)
collections(id, name, icon, sort, is_smart, smart_query_json)
collection_items(collection_id, clip_id, sort)
hotkeys(id, trigger_json, action_json, profile_id)
profiles(id, name, exe_match, preset_id, deck_page_id, hotkey_set_id)
presets(id, name, chain_json, is_builtin)
devices(id, name, pubkey, token_hash, paired_at, last_seen_at)
sources(id, name, url, mode, license_class, tos_url, verified_at, enabled)
```

---

## 11. Legal, policy, and fair play

### 11.1 Copyright
- Most meme audio and all Valorant audio is copyrighted by third parties.
- **Sounder doesn't host or bundle third-party copyrighted clips.**
- The bundled **Starter Pack** contains only CC0, CC-BY, or Pixabay-licensed audio, or original recordings and recreations we commission, with attribution stored for each clip.
- User imports are local and for personal use. The import dialog states that the user is responsible for having rights.
- yt-dlp usage may conflict with some platforms' ToS. The feature is user-initiated, single-item, with no bulk crawling. We need legal review before launch in each market.
- **Riot IP:** Follow Riot's "Legal Jibber Jabber" fan-content policy. If Sounder is free and non-commercial, limited use of Riot assets may be permissible. **If Sounder is monetized (Pro tier, ads), no Riot assets (icons, audio) may ship without a license.** In that case, agent icons are fetched only at runtime, or replaced with text and role glyphs.

### 11.2 Game ToS and anti-cheat
- Voice changers and soundboards that operate as an audio device are widely used with Valorant (Voicemod is a well-known example) and don't interact with the game process. Sounder must keep it that way.
- Required guarantees:
  - No reading or writing of the game's memory.
  - No modifying game files.
  - No overlay injection.
  - No simulated input into the game in Valorant profiles.
- Before each release, run a compatibility test pass with Vanguard enabled, plus a 2-week dogfood period on live accounts.

### 11.3 Comms etiquette and abuse prevention
- Valorant has comms penalties and voice evaluation. Spamming clips, very loud audio, or misleading game sounds can get players reported or muted.
- **Spam guard.** Per-profile cooldown (default: max 1 clip per 2 s, and max 10 clips per minute) can be turned off.
- **Loudness.** Normalization is on by default. "Ear-rape" clips are hidden until the user explicitly opts in, and the limiter is always on.
- **Fair-play tag.** `gameplay-misleading` clips are hidden in competitive game profiles by default (§8.2).
- **Explicit content.** Hidden by default, with an age gate on the Android Play listing.
- **Voice impersonation.** AI voice imports require the user to attest to rights. Models of real people are not offered in any curated catalog.

---

## 12. UX overview

### 12.1 Desktop main window

```
┌─────────────────────────────────────────────────────────────────────────────┐
│ Sounder        [Profile: VALORANT ▾]     Mic ● FX ● Female(natural) ▾  ⚙   │
├──────────────┬──────────────────────────────────────────────────────────────┤
│ ★ Favorites  │ 🔍 Search…            [Filters ▾]  Category ▸ Meme type ▸    │
│ ⏱ Recent     │ Chips: (Valorant ×) (Jett ×) (Ultimate ×) (Short ×)          │
│ 📁 Library   ├──────────────────────────────────────────────────────────────┤
│   Memes      │ ┌────┐ ┌────┐ ┌────┐ ┌────┐ ┌────┐ ┌────┐                    │
│   Valorant   │ │ 💥 │ │ 😭 │ │ 🗡 │ │ 🎺 │ │ 🔥 │ │ ❓ │   tiles w/ hotkey  │
│   SFX        │ │Boom│ │Sad │ │Watch│ │MLG │ │Ace │ │Huh │   badge, ★, ▶     │
│   Collections│ └────┘ └────┘ └────┘ └────┘ └────┘ └────┘                    │
│ 🧭 Explore   │                                                              │
│ 🎙 Voice Lab │                                                              │
│ ⌨ Macros     │                                                              │
│ 📱 Devices   │                                                              │
├──────────────┴──────────────────────────────────────────────────────────────┤
│ ▶ Now playing: "Watch this!" ▬▬▬▬▬▭▭ 0.8s/1.4s   [■ Stop all]  SB vol ▬▬▬▭ │
└─────────────────────────────────────────────────────────────────────────────┘
```

### 12.2 Android deck

```
┌──────────────────────────┐
│ Sounder Deck   ● PC-Rig  │
│ ◀ Favorites ▶  (page 1/4)│
│ ┌────┐┌────┐┌────┐┌────┐ │
│ │ 💥 ││ 😭 ││ 🗡 ││ 🎺 │ │
│ └────┘└────┘└────┘└────┘ │
│ ┌────┐┌────┐┌────┐┌────┐ │
│ │ 🔥 ││ ❓ ││ 🐸 ││ 🎻 │ │
│ └────┘└────┘└────┘└────┘ │
│ ┌────┐┌────┐┌────┐┌────┐ │
│ │ 🧊 ││ 💀 ││ 🎉 ││ 🔁 │ │
│ └────┘└────┘└────┘└────┘ │
├──────────────────────────┤
│ ■ STOP │ 🎙 FX: Female ▾ │
│ 🔇 Mic │ SB ▬▬▬▬▭        │
└──────────────────────────┘
```

### 12.3 First-run onboarding (under 3 minutes)
1. Install the virtual mic driver (one UAC prompt).
2. Pick a physical mic. A live meter shows input level and a noise-suppression preview.
3. Pick a headphone output for monitoring.
4. Choose a game profile. For **Valorant**, the app shows instructions with screenshots: *Settings → Audio → Voice Chat → Input Device = "Sounder Virtual Mic"*, and *Party/Team Voice Activation = Open Mic*, with Sounder PTT configured.
5. Run a test: "Say something" plays back your transformed voice, then "Play a clip" confirms the routing.
6. Optionally pair a phone via QR code.

---

## 13. Release plan and milestones

| Phase | Scope | Exit criteria |
|---|---|---|
| **M0 – Spike (2 wks)** | WASAPI capture → pitch/formant → VB-Cable loop. Measure latency. | ≤ 20 ms measured; audible in Valorant custom game |
| **M1 – MVP Desktop (8 wks)** | Routing, 10 DSP presets, soundboard engine, import + normalization, library + filters, favorites, global hotkeys, Sounder PTT, Valorant/Discord profiles, starter pack (CC0) | 20 alpha users; zero Vanguard incidents in a 2-week dogfood |
| **M2 – Android Deck (5 wks, parallel from week 5)** | Pairing, mDNS, WSS, deck grid, pages, stop all, preset switch, browse with filters | p95 tap latency ≤ 80 ms; reconnect ≤ 3 s |
| **M3 – Content and Explore (4 wks)** | Explore tab, URL import (yt-dlp), trending feed JSON, Valorant wizard + agent metadata, whisper search, auto-tagging | 80% of imports auto-tagged correctly in at least 1 facet |
| **Public beta (v1.0)** | Above + stability, auto-update, signed installer | Crash-free sessions ≥ 99.5% |
| **v1.1** | Own virtual mic driver, AI voices (RVC/DirectML), macro sequences, MIDI, web deck PWA, Stream Deck plugin, Hindi/ES/PT/JP | |
| **v1.2** | Cloud library sync, community packs (CC-only hosting), iOS deck, separate stream mix output for OBS | |

---

## 14. Success metrics (KPIs)

| Metric | Target (90 days post-launch) |
|---|---|
| Onboarding completion (heard first clip) | ≥ 75% of installs |
| D7 / D30 retention | ≥ 35% / ≥ 18% |
| Clips played per active session | ≥ 8 |
| % of DAU using the Android deck | ≥ 30% |
| Median clips in library per user | ≥ 40 |
| Avg favorites per user | ≥ 10 |
| Reports of anti-cheat issues | 0 confirmed bans attributable to Sounder |
| p95 added mic latency (DSP) | ≤ 20 ms |
| Crash-free sessions | ≥ 99.5% |

---

## 15. Monetization options (decision pending)

| Model | Notes |
|---|---|
| **Free + Pro ($3.99/mo or $24.99 lifetime)** | Pro: AI voices, unlimited deck pages, multi-device, cloud sync, macro sequences. **Note:** Any paid tier means no Riot assets bundled (§11.1). |
| Fully free / open-source | Simplest legal posture for fan-content use. Donation-supported. |
| Creator packs marketplace | Only original or licensed audio. Revenue share with creators. |

---

## 16. Risks and mitigations

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| Virtual driver signing cost and complexity | High | High | Use licensed VB-Cable for MVP. Start EV cert and attestation signing early. |
| Anti-cheat flags the app | Low–Med | Critical | Strict no-touch policy for the game process. Signed binaries. Engage Riot/EAC developer relations. Regression testing each patch. |
| Copyright takedowns (DMCA) | Med | High | No third-party audio hosting. Metadata-only trending feed. Per-source kill switch in `sources.yaml`. |
| yt-dlp breakage or platform blocks | High | Med | Separate updater channel. Graceful error with a "download manually and drag in" fallback. |
| Formant-less voices sound fake | Med | Med | Formant shifting is required in all gender/age presets. A/B tests with listeners. |
| AI voice latency or GPU contention with the game | Med | Med | Adaptive block size. Auto-fallback to DSP. GPU usage cap. |
| Wi-Fi latency spikes on the deck | Med | Low | Use a 5 GHz band. Optional USB `adb reverse` mode. Show a latency indicator on the deck. |
| Players get reported for comms abuse | Med | Med | Spam guard, normalization, hidden misleading SFX, etiquette tips during onboarding. |

---

## 17. Open questions

1. Monetized or free/non-commercial? This decides how Riot assets can be used (§11.1, §15).
2. Should we license VB-Cable for redistribution, or require users to install it themselves for the MVP?
3. Tauri (Rust) vs. WinUI 3 (.NET): does the team have more Rust or C# expertise?
4. Should we offer a separate "stream mix" output in v1.0 for streamers, or defer it to v1.2?
5. Which regional meme packs get first-class curation at launch (Desi/Hindi, LATAM, BR)?
6. Will we run community pack hosting, given the moderation and DMCA overhead?

---

## Appendix A — Valorant setup checklist (shown in app)
- [ ] Valorant → Settings → Audio → Voice Chat → **Input Device: Sounder Virtual Mic** (in v1.0, which uses VB-Cable, this device is called **"CABLE Output (VB-Audio Virtual Cable)"**)
- [ ] Windows → Sound → make sure **"CABLE Input" is not the default playback device**. Otherwise game and desktop audio leak into your mic.
- [ ] **Party Voice Activation / Team Voice Activation: Open Mic** (Sounder handles PTT), or keep game PTT and accept that clips play only while it's held
- [ ] **Input volume:** 100%. Sounder handles gain.
- [ ] Windows → Sound → Sounder Virtual Mic → **disable "Allow applications to take exclusive control"** so Discord and Valorant can share it
- [ ] Sounder PTT key set to something not bound in Valorant, for example `Mouse4`, after rebinding conflicts
- [ ] Test in **Range** or a **Custom Game** with a friend before ranked

## Appendix B — Glossary
- **LUFS:** Loudness Units relative to Full Scale. Perceived loudness measure used for normalization.
- **Formant:** The resonant frequencies of the vocal tract. Shifting them changes perceived gender and age independently of pitch.
- **RVC:** Retrieval-based Voice Conversion. A neural voice-to-voice model.
- **WASAPI:** Windows Audio Session API. Low-latency audio I/O.
- **SysVAD:** Microsoft's sample virtual audio driver.
- **mDNS / DNS-SD:** Zero-config service discovery on a local network.

## Appendix C — Target hardware: RTX 3070 Ti Laptop (8 GB)
*Researched and adversarially verified on 2026-12-28. AI figures are extrapolated from published benchmarks. No public RVC measurement exists for this exact GPU, so benchmark it on the real laptop before committing to the v1.1 targets.*

| Feature | Verdict on this laptop | Notes |
|---|---|---|
| DSP voice presets, noise suppression, soundboard, hotkeys, phone deck (v1.0) | **Works with large headroom** | CPU only: under 2–3% of a 12th-gen H or Ryzen 6000H CPU. No measurable FPS loss in Valorant. The GPU is not used. |
| Speech-to-text search (whisper.cpp) | Works | Keep it on the CPU so it doesn't compete with the game. |
| AI voices (RVC, v1.1) next to Valorant | **Feasible with conditions** | About 150–200 ms latency and 25–50% GPU time. Needs the game's FPS capped to the refresh rate, the dGPU selected explicitly (on Optimus laptops DirectML adapter 0 is often the iGPU), and AC power (on battery, GPU performance drops 58–80%). An RVC v2 model needs about 1–2 GB of VRAM. |
| AI voices next to GPU-bound AAA games | Not realistic | The game uses 6–8 GB of VRAM and 100% of the GPU. Fall back to DSP. |

**Inference stack for v1.1.**
- DirectML is in maintenance mode (since 2025-07). Prefer ONNX Runtime with NVIDIA's TensorRT for RTX execution provider in FP16.
- Keep DirectML or the WebGPU execution provider as the cross-vendor fallback.
- Don't ship the CUDA execution provider: cuDNN and cuBLAS add 1.1–1.8 GB.

**Laptop-specific pitfalls to handle in onboarding and docs.**
- **OEM GPU modes:** "Eco", "Hybrid-iGPU-only" and similar modes disconnect the dGPU.
- **OEM audio suites:** Nahimic and Sonic Studio process the mic. Recommend turning them off for the physical mic.
- **Windows communications ducking:** reduces other sounds by 80% by default. Recommend setting it to "Do nothing".
- **Bluetooth headsets:** switch to HFP mono when the mic is in use. Recommend a wired or 2.4 GHz headset.
- **Headset over speakers:** laptop fans run at about 50–55 dB(A) under load, and v1.0 has no echo cancellation.
- **Phone deck networking:** Windows 11 marks new networks Public, and guest or campus Wi-Fi often isolates clients. Provide fallbacks: manual IP entry, the Windows Mobile Hotspot, and `adb reverse` over USB.
- **Build and test on the laptop itself:** Windows-specific code paths (WASAPI, hooks, SendInput, MMCSS) can only be verified on Windows. Also sign binaries early, because Smart App Control and Defender are hostile to unsigned apps that use input hooks.
