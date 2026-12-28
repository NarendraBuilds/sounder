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
pub use net::{computer_name, lan_ipv4_addresses};
pub use thread::{ProAudioGuard, boost_current_thread_pro_audio};

#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("not supported on this platform")]
    Unsupported,
    #[error("os error: {0}")]
    Os(String),
}

/// Open the OS sound settings (Windows: the classic `mmsys.cpl` dialog; macOS: Audio MIDI Setup).
pub fn open_sound_settings() -> Result<(), PlatformError> {
    // STUB
    Err(PlatformError::Unsupported)
}
