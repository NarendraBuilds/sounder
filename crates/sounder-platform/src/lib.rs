//! OS integration for Sounder. Windows is the product target; macOS/Linux builds compile with
//! graceful fallbacks so the rest of the stack can be developed and tested anywhere.
//!
//! Everything Windows-specific in the workspace lives in this crate (behind `cfg(windows)`).

pub mod foreground;
pub mod keys;
pub mod mouse;
pub mod net;
pub mod thread;

pub use foreground::foreground_process_name;
pub use mouse::{MouseButton, MouseEvent, MouseHook, start_mouse_hook};
pub use net::{computer_name, is_lan_interface, lan_ipv4_addresses, public_network_connected};
pub use thread::{ProAudioGuard, boost_current_thread_pro_audio};

/// Errors from OS integration calls.
#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    /// The feature does not exist on this OS (e.g. the mouse hook on macOS).
    #[error("not supported on this platform")]
    Unsupported,
    /// The OS call failed, or the input could not be mapped (e.g. an unknown key name).
    #[error("os error: {0}")]
    Os(String),
}

/// Open the OS sound settings (Windows: the classic `mmsys.cpl` dialog; macOS: Audio MIDI Setup;
/// Linux: `pavucontrol`, falling back to GNOME's sound panel).
///
/// The launcher process is reaped on a background thread so no zombie is left behind.
pub fn open_sound_settings() -> Result<(), PlatformError> {
    let candidates: &[(&str, &[&str])] = if cfg!(windows) {
        &[("control", &["mmsys.cpl"])]
    } else if cfg!(target_os = "macos") {
        &[("open", &["-a", "Audio MIDI Setup"])]
    } else if cfg!(target_os = "linux") {
        &[("pavucontrol", &[]), ("gnome-control-center", &["sound"])]
    } else {
        &[]
    };
    let mut last_error = None;
    for (program, args) in candidates {
        match std::process::Command::new(program).args(*args).spawn() {
            Ok(mut child) => {
                let _ = std::thread::Builder::new().name("sounder-open-settings".into()).spawn(move || {
                    let _ = child.wait();
                });
                return Ok(());
            }
            Err(e) => last_error = Some(format!("{program}: {e}")),
        }
    }
    match last_error {
        Some(msg) => Err(PlatformError::Os(msg)),
        None => Err(PlatformError::Unsupported),
    }
}
