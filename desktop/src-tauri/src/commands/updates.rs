//! App updates: `check_for_update` and `install_update`, through `tauri-plugin-updater`.
//!
//! `.github/workflows/release.yml` publishes each release on GitHub with a `latest.json`
//! manifest. The endpoint and the public key that every download must be signed with are in
//! `tauri.conf.json` (`plugins.updater`). The webview never talks to the updater directly, so
//! it needs no updater permissions and the CSP stays closed.
//!
//! On Windows, installing hands the verified NSIS installer to Windows (passive mode: a
//! progress bar, no questions), and the plugin exits the app; the installer starts the new
//! version when it is done.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sounder_model::{UpdateInfo, UpdatePhase, UpdateProgress};
use tauri::{AppHandle, Emitter, Wry};
use tauri_plugin_updater::{Error as UpdaterError, Update, UpdaterExt};

use super::{CmdResult, Core};
use crate::app_core::AppCore;
use crate::events::EV_UPDATE;

/// Set while an install runs, so a second click doesn't start a second download.
static INSTALLING: AtomicBool = AtomicBool::new(false);

/// `check_for_update`: the newer release, or `None` when this is the latest version.
#[tauri::command]
pub async fn check_for_update(app: AppHandle<Wry>) -> CmdResult<Option<UpdateInfo>> {
    Ok(find_update(&app, None).await?.map(|u| update_info(&u)))
}

/// `install_update`: download, verify and install the latest release, then restart.
///
/// Emits `app://update` progress. Resolves only if the install failed (the app restarts
/// otherwise), so every `Err` is shown to the user.
#[tauri::command]
pub async fn install_update(app: AppHandle<Wry>, core: Core<'_>) -> CmdResult<()> {
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return Err("An update is already being installed.".into());
    }
    let result = install(&app, core.inner().clone()).await;
    INSTALLING.store(false, Ordering::SeqCst);
    result
}

async fn install(app: &AppHandle<Wry>, core: Arc<AppCore>) -> CmdResult<()> {
    let shut_down = Arc::new(AtomicBool::new(false));
    let update = find_update(app, Some(ShutdownHook { core, shut_down: shut_down.clone() }))
        .await?
        .ok_or_else(|| "Sounder is already up to date.".to_string())?;
    tracing::info!("downloading update {} (running {})", update.version, update.current_version);

    let mut progress = ProgressThrottle::default();
    emit_progress(app, UpdatePhase::Downloading, 0, None);
    let bytes = update
        .download(
            |chunk, total| {
                if let Some((downloaded, total)) = progress.add(chunk, total) {
                    emit_progress(app, UpdatePhase::Downloading, downloaded, total);
                }
            },
            || {},
        )
        .await
        .map_err(|e| {
            tracing::warn!("update download failed: {e}");
            install_message(&e)
        })?;

    emit_progress(app, UpdatePhase::Installing, bytes.len() as u64, Some(bytes.len() as u64));
    tracing::info!("installing update {}", update.version);
    // Off the async runtime: on Windows the shutdown hook below blocks on the core's runtime.
    let result = tauri::async_runtime::spawn_blocking(move || update.install(bytes))
        .await
        .map_err(|e| format!("The update could not be installed: {e}"))?;
    match result {
        // Windows never gets here (the plugin exits once the installer is running); elsewhere the
        // new version is in place and needs a restart.
        Ok(()) => app.restart(),
        Err(e) => {
            tracing::error!("update install failed: {e}");
            if shut_down.load(Ordering::SeqCst) {
                // The core already stopped for the installer, which then failed to start:
                // restart into the current version rather than leave a dead app running.
                app.restart();
            }
            Err(install_message(&e))
        }
    }
}

/// Stops the core cleanly (audio, hotkeys, deck server, settings flushed) right before the
/// Windows installer starts, because the plugin then ends the process with `exit(0)`.
struct ShutdownHook {
    core: Arc<AppCore>,
    shut_down: Arc<AtomicBool>,
}

async fn find_update(app: &AppHandle<Wry>, hook: Option<ShutdownHook>) -> CmdResult<Option<Update>> {
    let mut builder = app.updater_builder();
    if let Some(ShutdownHook { core, shut_down }) = hook {
        builder = builder.on_before_exit(move || {
            shut_down.store(true, Ordering::SeqCst);
            core.shutdown();
        });
    }
    let updater = builder.build().map_err(|e| {
        tracing::error!("updater setup failed: {e}");
        check_message(&e)
    })?;
    match updater.check().await {
        Ok(update) => Ok(update),
        // No release (or no manifest on it) yet: nothing to update to.
        Err(UpdaterError::ReleaseNotFound) => {
            tracing::info!("update check: no published release found");
            Ok(None)
        }
        Err(e) => {
            tracing::warn!("update check failed: {e}");
            Err(check_message(&e))
        }
    }
}

fn update_info(update: &Update) -> UpdateInfo {
    UpdateInfo {
        version: update.version.clone(),
        current_version: update.current_version.clone(),
        notes: update.body.clone().map(|b| b.trim().to_string()).filter(|b| !b.is_empty()),
        // `pub_date` is RFC 3339 in `latest.json`; take it as published.
        date: update.raw_json.get("pub_date").and_then(|d| d.as_str()).map(str::to_string),
    }
}

fn emit_progress(app: &AppHandle<Wry>, phase: UpdatePhase, downloaded: u64, total: Option<u64>) {
    if let Err(e) = app.emit(EV_UPDATE, UpdateProgress { phase, downloaded, total }) {
        tracing::debug!("emit {EV_UPDATE} failed: {e}");
    }
}

/// Coalesces download chunks into at most ~100 progress events (every 1%, or every 512 KiB
/// when the size is unknown).
#[derive(Debug, Default)]
struct ProgressThrottle {
    downloaded: u64,
    reported: u64,
}

impl ProgressThrottle {
    const UNKNOWN_STEP: u64 = 512 * 1024;

    /// Count `chunk` bytes; returns `(downloaded, total)` when an event is due.
    fn add(&mut self, chunk: usize, total: Option<u64>) -> Option<(u64, Option<u64>)> {
        self.downloaded += chunk as u64;
        let step = match total {
            Some(t) if t > 0 => (t / 100).max(1),
            _ => Self::UNKNOWN_STEP,
        };
        let finished = total.is_some_and(|t| self.downloaded >= t);
        if self.downloaded - self.reported >= step || (finished && self.downloaded != self.reported) {
            self.reported = self.downloaded;
            return Some((self.downloaded, total));
        }
        None
    }
}

/// Message for a failed check (or updater setup).
fn check_message(e: &UpdaterError) -> String {
    match e {
        UpdaterError::TargetNotFound(_) | UpdaterError::TargetsNotFound(_) => {
            "The latest release has no installer for this system. Updates are published for 64-bit Windows.".into()
        }
        UpdaterError::UnsupportedOs | UpdaterError::UnsupportedArch => "Updates aren't available on this system.".into(),
        UpdaterError::Reqwest(_) | UpdaterError::Network(_) | UpdaterError::Io(_) => {
            "Couldn't reach GitHub to check for updates. Check your internet connection and try again.".into()
        }
        UpdaterError::Serialization(_) | UpdaterError::Semver(_) => {
            "The update server sent a release description Sounder can't read. Try again later.".into()
        }
        UpdaterError::EmptyEndpoints | UpdaterError::InsecureTransportProtocol | UpdaterError::UrlParse(_) => {
            format!("Updates aren't set up in this build: {e}")
        }
        _ => format!("Couldn't check for updates: {e}"),
    }
}

/// Message for a failed download or install.
fn install_message(e: &UpdaterError) -> String {
    match e {
        UpdaterError::Minisign(_)
        | UpdaterError::SignatureUtf8(_)
        | UpdaterError::Base64(_)
        | UpdaterError::SignedVersionMismatch { .. }
        | UpdaterError::MissingSignedVersion => {
            "The downloaded update failed its signature check, so it was not installed.".into()
        }
        UpdaterError::Reqwest(_) | UpdaterError::Network(_) => {
            "The update download failed. Check your internet connection and try again.".into()
        }
        UpdaterError::Io(io) => format!("Couldn't start the update installer: {io}"),
        _ => format!("The update could not be installed: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_reported_every_percent_and_at_the_end() {
        let mut p = ProgressThrottle::default();
        let total = Some(1000);
        assert_eq!(p.add(5, total), None);
        assert_eq!(p.add(5, total), Some((10, total)));
        assert_eq!(p.add(9, total), None);
        assert_eq!(p.add(981, total), Some((1000, total)));
        // Nothing new to report.
        assert_eq!(p.add(0, total), None);
    }

    #[test]
    fn unknown_sizes_report_every_512_kib() {
        let mut p = ProgressThrottle::default();
        assert_eq!(p.add(256 * 1024, None), None);
        assert_eq!(p.add(256 * 1024, None), Some((512 * 1024, None)));
        assert_eq!(p.add(1, None), None);
    }

    #[test]
    fn the_last_chunk_is_always_reported() {
        let mut p = ProgressThrottle::default();
        assert_eq!(p.add(995, Some(1000)), Some((995, Some(1000))));
        // Below the 1% step, but it completes the download.
        assert_eq!(p.add(5, Some(1000)), Some((1000, Some(1000))));
    }

    #[test]
    fn errors_read_as_user_messages() {
        assert!(check_message(&UpdaterError::TargetNotFound("windows-x86_64".into())).contains("64-bit Windows"));
        assert!(check_message(&UpdaterError::Network("timed out".into())).contains("Check your internet connection"));
        assert!(check_message(&UpdaterError::EmptyEndpoints).starts_with("Updates aren't set up"));
        assert!(install_message(&UpdaterError::MissingSignedVersion).contains("signature check"));
        assert!(install_message(&UpdaterError::Network("status 404".into())).contains("download failed"));
        let io = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "access denied");
        assert!(install_message(&UpdaterError::Io(io)).starts_with("Couldn't start the update installer"));
    }
}
