# First test on the Windows laptop

This is a checklist for the first run on real hardware (Windows 11, RTX 3070 Ti laptop, Valorant). The Mac only checks the
Windows-only code at compile time. This plan is the first time audio devices, WASAPI, hotkeys inside a game and the firewall are
exercised. Write down anything that fails, along with the log file (see the end).

## 0. Get the builds

Choose one:

- **CI artifacts:** push the repo to GitHub, then download `sounder-windows-installer` (the NSIS `.exe`) and `sounder-deck-debug-apk`
  from the workflow run.
- **Build on the laptop:** install Rust (MSVC), VS 2022 Build Tools (*Desktop development with C++*) and Bun, then run:
  ```powershell
  cd desktop
  bun install
  bun run tauri build --bundles nsis     # -> target\release\bundle\nsis\Sounder_*_x64-setup.exe
  ```
  For a faster first pass, `bun run tauri dev` runs it unpackaged with logs in the terminal.

The installer is unsigned, so SmartScreen shows "Windows protected your PC" → **More info → Run anyway**. If **Smart App
Control** is on, it may block unsigned apps completely. Use `tauri dev` in that case.

## 1. Before launching

1. Install VB-Cable (README §1.1) and **reboot**.
2. In *Sound settings*, check that the default **playback** device is your headset (not *CABLE Input*). Then on *CABLE Output*
   → Properties → Advanced, untick *exclusive control*.
3. Plug in the charger. Set the NVIDIA/OEM power mode to *Performance*.
4. Turn off Nahimic / Sonic Studio / Dolby mic effects if your laptop has them.

## 2. Desktop app on its own (≈10 min)

| # | Do | Expect |
|---|---|---|
| 2.1 | Launch Sounder | The window appears and the onboarding starts. It finds VB-Cable and preselects **CABLE Input** as the output. |
| 2.2 | Pick your headset mic and headphones | Mic meter moves when you talk. The top bar shows the engine running (no error toast). |
| 2.3 | Choose a voice → try *Female*, *Deep*, *Robot*; hold **Hold to compare (A/B)** | You hear the effect in your headphones if *monitor voice* is on. Holding A/B gives your dry voice. No crackles. |
| 2.4 | Windows *Sound → Recording → CABLE Output → Listen to this device* (temporarily) | You hear the processed voice coming out of the cable. That is exactly what the game receives. Turn *Listen* off again afterwards. |
| 2.5 | Library: play a starter-pack clip | You hear it in the headphones (monitor) and on CABLE Output. |
| 2.6 | Drag an mp3/wav onto the library | It imports, gets trimmed and normalized, and plays. |
| 2.7 | Hotkeys: bind a clip to `Ctrl+Alt+1` and another to `Mouse4` | Both fire while another app (e.g. Notepad) is focused. |
| 2.8 | Press **Panic** | All clips stop at once and the voice effect turns off. |
| 2.9 | Unplug and replug the headset | The engine recovers without restarting the app (or shows a clear device error and recovers after you reselect). |
| 2.10 | Task Manager | Sounder plus WebView2 stay under ~300 MB RAM, with low single-digit % CPU while idle with voice FX on. |
| 2.11 | Valorant voice lines: *Explore → VALORANT agents → Jett*. Press ▶ on two lines, **Add** one, then **Add all (n)** on the *Kills* section and press **Cancel** halfway once; reopen and finish it. Open *Hush* (or the newest agent). | Jett's lines load within a few seconds, grouped by wiki section with transcripts. ▶ plays the line in the headphones and turns into ■. The first **Add** asks once for the personal-use (© Riot Games) confirmation. Added lines show **Added ✓**, the progress bar counts up two at a time, Cancel stops it, and the second run adds only what's missing. **Show N in Library** lists the clips, named after their transcript and tagged *Valorant · Jett · Duelist* plus the line type, and they play into the cable. An agent without lines shows "No voice lines … yet". With Wi-Fi off, the panel says it can't reach the Valorant Wiki and **Try again** recovers once it's back on. |

## 3. Phone deck (≈5 min)

1. Install the APK (`adb install app-debug.apk`, or copy it to the phone and allow "install unknown apps").
2. On the PC, go to **Deck → Pair a phone**. When Windows Firewall asks, allow **Private networks**. If your Wi-Fi is *Public*,
   switch it to Private (README §3).
3. On the phone, tap **Scan QR code** and scan the code on the PC.
4. Tap tiles. Clips should play on the PC within ~100 ms. Try stop all, mute and changing the voice preset from the phone.
5. Lock the phone for a minute, then unlock it. It should reconnect by itself.
6. Fallbacks if it won't connect: Windows Mobile Hotspot, or USB `adb reverse tcp:47820 tcp:47820` with host `127.0.0.1`.

## 4. Valorant (≈10 min, use the Range / a custom game)

1. Valorant *Settings → Audio → Voice Chat*:
   - Input device: **CABLE Output (VB-Audio Virtual Cable)**
   - Party/Team voice: **Open Mic**
   - Input volume 100%
2. Use the in-game **mic test** bar. It should move when you talk (via Sounder's gate / PTT) and when a clip plays.
3. With the game focused (fullscreen), press your clip hotkeys and Mouse4 PTT. They must fire. If they don't, and Valorant runs
   elevated, start Sounder *as administrator* once to confirm it's a UIPI issue, and note it.
4. Ask a friend in a custom game whether the voice sounds natural, whether clips are loud but not clipping, and whether there is
   noticeable delay.
5. With the voice effect on, watch FPS (Valorant's own counter). The expected impact is negligible: it's CPU DSP, ≈2–3% of one
   core.

## 5. What to send back if something breaks

- The step number and what happened.
- Logs: `%APPDATA%\app.sounder.desktop\logs\sounder.log` (or the terminal output of `bun run tauri dev`). Set
  `RUST_LOG=debug` before launching for more detail.
- For audio problems: your mic / headset model, the Windows sample rate of each device (*Sound → device → Properties →
  Advanced*), and whether it is Bluetooth.
