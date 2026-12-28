# Releasing Sounder

Installed copies of Sounder update themselves from GitHub Releases. Each release has:

- the Windows installer (`Sounder_X.Y.Z_x64-setup.exe`) and its signature (`.sig`),
- `latest.json`, the manifest the app reads from
  `https://github.com/NarendraBuilds/sounder/releases/latest/download/latest.json`,
- the Android deck APK (`sounder-deck-vX.Y.Z-debug.apk`).

[`.github/workflows/release.yml`](../.github/workflows/release.yml) builds and publishes all of this when you push a
`vX.Y.Z` tag. CI builds from `ci.yml` are **not** signed for the updater, and they can't update themselves.

## One-time setup

### 1. Back up the signing key, now

The updater key pair was generated with `tauri signer generate` and saved in your home folder:

| File | What it is |
|---|---|
| `~/.tauri/sounder-updater.key` | **Private key.** Signs every update. Keep it secret. |
| `~/.tauri/sounder-updater.key.pub` | Public key. It is already in `desktop/src-tauri/tauri.conf.json` → `plugins.updater.pubkey`. |

> **If the private key is lost, every installed copy of Sounder can never update again.** The app only accepts updates
> signed by the key whose public half it was built with. A new key would need a new public key in the app, and the old
> installs would reject it. Their users would have to download and reinstall Sounder by hand.
>
> Store a copy of `~/.tauri/sounder-updater.key` somewhere safe and offline, such as a password manager or an encrypted
> USB drive. Never commit it, paste it into an issue or chat, or send it to anyone.

The key has **no password**.

### 2. Add the repository secrets

GitHub → the repository → **Settings → Secrets and variables → Actions → New repository secret**:

| Secret | Value |
|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | The full contents of `~/.tauri/sounder-updater.key`. Copy it straight to the clipboard without printing it: `pbcopy < ~/.tauri/sounder-updater.key` (macOS) or `Get-Content ~\.tauri\sounder-updater.key -Raw \| Set-Clipboard` (Windows). |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | *Leave this unset.* The key has an empty password, and GitHub can't store an empty secret. When it is unset the Tauri CLI assumes an empty password. Add it only if you ever switch to a key that has a password. |

If `TAURI_SIGNING_PRIVATE_KEY` is missing, the release workflow stops at its first step with an error saying so.

## Cutting a release

1. **Bump the version** on `main`. The script updates `Cargo.toml` (workspace version, which the Rust crates inherit),
   `Cargo.lock`, `desktop/src-tauri/tauri.conf.json` and `desktop/package.json`:

   ```bash
   ./scripts/bump-version.sh 0.1.1
   git commit -am "Release v0.1.1"
   ```

2. **Tag it.** The tag must be `v` followed by that exact version, or the workflow refuses to build. The message of an
   annotated tag becomes the release notes, shown on GitHub and in the app's update panel:

   ```bash
   git tag -a v0.1.1 -m "Sounder 0.1.1" -m "- Faster clip import
   - Fixed the deck reconnecting after sleep"
   ```

   (The first `-m` is the title. Each later `-m` is a paragraph of the notes.)

3. **Push the commit and the tag:**

   ```bash
   git push origin main v0.1.1
   ```

4. Watch **Actions → Release**. When it finishes, the release is published (not a draft), with the installer, the `.sig`
   file, `latest.json` and the APK. From then on, installed copies offer the update. They check a few seconds after start,
   or right away with *Settings → Interface & About → Check for updates*.

To rebuild a release whose tag already exists (for example after fixing a missing secret), use **Actions → Release → Run
workflow** and enter the tag. Assets already on the release are replaced.

## The first release

Copies installed from CI artifacts, or from any build before the updater existed, can't update themselves. Install the
first release made by this workflow by hand, once. Every later version arrives through the in-app updater.

## How an update installs (Windows)

1. The app downloads `latest.json`, compares versions, then downloads the installer it names.
2. The installer's signature is checked against the public key compiled into the app. A bad or missing signature means
   nothing is installed.
3. Sounder shuts down cleanly (audio, hotkeys and the deck server stop, settings are saved), then runs the NSIS installer in
   **passive** mode: a progress window, no questions. Sounder installs per user, so there is no admin (UAC) prompt.
4. The installer replaces the app and starts the new version.

## Troubleshooting

- **"Version mismatch" in the workflow.** The tag doesn't equal the version in `Cargo.toml` / `tauri.conf.json`. Run
  `./scripts/bump-version.sh X.Y.Z`, commit, delete and re-create the tag on that commit (`git tag -d vX.Y.Z`,
  `git push origin :refs/tags/vX.Y.Z`), then push it again.
- **The app says it is up to date, but a release exists.** The release must be published (not a draft or pre-release) and
  must have `latest.json` attached. The app only offers versions newer than its own.
- **"The update server sent a release description Sounder can't read."** `latest.json` on the latest release is broken.
  Re-run the workflow for that tag.
- **"failed its signature check".** The release was signed with a different key than the one in the installed app's
  `pubkey`. Use the original `~/.tauri/sounder-updater.key`.
