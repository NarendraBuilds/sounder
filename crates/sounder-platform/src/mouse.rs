//! Global mouse side-button capture (Mouse4/Mouse5), which Tauri's global-shortcut plugin cannot bind.
//! Windows: a `WH_MOUSE_LL` low-level hook on a dedicated thread with its own message loop.
//! The hook only *observes* (always calls `CallNextHookEx`) — it never blocks input to the game.

use crate::PlatformError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// Mouse4 / XBUTTON1 ("back").
    X1,
    /// Mouse5 / XBUTTON2 ("forward").
    X2,
    Middle,
}

impl MouseButton {
    /// Accelerator-style name used in Sounder hotkey strings: `Mouse4`, `Mouse5`, `MouseMiddle`.
    pub fn name(self) -> &'static str {
        match self {
            MouseButton::X1 => "Mouse4",
            MouseButton::X2 => "Mouse5",
            MouseButton::Middle => "MouseMiddle",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "Mouse4" => Some(MouseButton::X1),
            "Mouse5" => Some(MouseButton::X2),
            "MouseMiddle" => Some(MouseButton::Middle),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseEvent {
    pub button: MouseButton,
    pub pressed: bool,
}

/// Uninstalls the hook and stops its thread when dropped.
pub struct MouseHook {
    _private: (),
}

/// Start observing side buttons. The callback runs on the hook thread and must return quickly.
pub fn start_mouse_hook(callback: Box<dyn Fn(MouseEvent) + Send + Sync + 'static>) -> Result<MouseHook, PlatformError> {
    // STUB
    let _ = callback;
    Err(PlatformError::Unsupported)
}
