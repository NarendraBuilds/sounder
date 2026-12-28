//! Synthetic key presses for the optional "auto-press game PTT while a clip plays" feature
//! (PRD FR-3.6). Disabled by default and never used in competitive profiles.

use crate::PlatformError;

/// Press (`down = true`) or release a key given in accelerator syntax (`"V"`, `"F13"`, `"CapsLock"`).
/// Windows: `SendInput` with scan codes.
pub fn send_key(key: &str, down: bool) -> Result<(), PlatformError> {
    // STUB
    let _ = (key, down);
    Err(PlatformError::Unsupported)
}
