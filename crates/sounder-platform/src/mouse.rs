//! Global mouse side-button capture (Mouse4/Mouse5), which Tauri's global-shortcut plugin cannot bind.
//! Windows: a `WH_MOUSE_LL` low-level hook on a dedicated thread with its own message loop.
//! The hook only *observes* (always calls `CallNextHookEx`) — it never blocks input to the game.

use crate::PlatformError;

/// A mouse button Sounder can bind as a hotkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// Mouse4 / XBUTTON1 ("back").
    X1,
    /// Mouse5 / XBUTTON2 ("forward").
    X2,
    /// Wheel click.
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

    /// Inverse of [`MouseButton::name`] (exact match).
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "Mouse4" => Some(MouseButton::X1),
            "Mouse5" => Some(MouseButton::X2),
            "MouseMiddle" => Some(MouseButton::Middle),
            _ => None,
        }
    }
}

/// A press or release of a bindable mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseEvent {
    /// Which button changed.
    pub button: MouseButton,
    /// `true` on press, `false` on release.
    pub pressed: bool,
}

/// Window-message ids (identical on every Windows version; duplicated here so the decoder is
/// testable on any platform).
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MBUTTONUP: u32 = 0x0208;
const WM_XBUTTONDOWN: u32 = 0x020B;
const WM_XBUTTONUP: u32 = 0x020C;
const XBUTTON1: u32 = 0x0001;
const XBUTTON2: u32 = 0x0002;

/// Translate a low-level mouse hook message (`wParam`) and `MSLLHOOKSTRUCT::mouseData` into an
/// event. For X buttons the high word of `mouse_data` says which one. Other messages → `None`.
pub fn decode(message: u32, mouse_data: u32) -> Option<MouseEvent> {
    let (button, pressed) = match message {
        WM_MBUTTONDOWN => (MouseButton::Middle, true),
        WM_MBUTTONUP => (MouseButton::Middle, false),
        WM_XBUTTONDOWN | WM_XBUTTONUP => {
            let button = match mouse_data >> 16 {
                XBUTTON1 => MouseButton::X1,
                XBUTTON2 => MouseButton::X2,
                _ => return None,
            };
            (button, message == WM_XBUTTONDOWN)
        }
        _ => return None,
    };
    Some(MouseEvent { button, pressed })
}

/// Callback invoked on the hook thread for every decoded event.
pub type MouseCallback = Box<dyn Fn(MouseEvent) + Send + Sync + 'static>;

/// Uninstalls the hook and stops its thread when dropped.
pub struct MouseHook {
    /// OS id of the hook thread (target of `PostThreadMessageW(WM_QUIT)`).
    #[cfg_attr(not(windows), allow(dead_code))]
    thread_id: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

impl std::fmt::Debug for MouseHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MouseHook").field("thread_id", &self.thread_id).finish()
    }
}

impl Drop for MouseHook {
    fn drop(&mut self) {
        #[cfg(windows)]
        win::post_quit(self.thread_id);
        if let Some(join) = self.join.take() {
            // Dropping from inside the callback (i.e. on the hook thread) must not self-join.
            if join.thread().id() != std::thread::current().id() {
                let _ = join.join();
            }
        }
    }
}

/// Start observing side buttons. The callback runs on the hook thread and must return quickly
/// (Windows silently removes low-level hooks that take longer than ~300 ms).
///
/// Errors: [`PlatformError::Unsupported`] off Windows; [`PlatformError::Os`] if the hook cannot be installed.
pub fn start_mouse_hook(callback: MouseCallback) -> Result<MouseHook, PlatformError> {
    #[cfg(windows)]
    {
        win::start(callback)
    }
    #[cfg(not(windows))]
    {
        let _ = callback;
        Err(PlatformError::Unsupported)
    }
}

#[cfg(windows)]
mod win {
    use super::{MouseCallback, MouseHook, decode};
    use crate::PlatformError;
    use std::cell::RefCell;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::mpsc;
    use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, HC_ACTION, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetWindowsHookExW,
        UnhookWindowsHookEx, WH_MOUSE_LL, WM_QUIT, WM_USER,
    };
    use windows::core::PCWSTR;

    thread_local! {
        /// The hook procedure has no user-data pointer; it always runs on the installing thread.
        static CALLBACK: RefCell<Option<MouseCallback>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 && lparam.0 != 0 {
            // SAFETY: for WH_MOUSE_LL with HC_ACTION, lParam points to a valid MSLLHOOKSTRUCT.
            let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            if let Some(event) = decode(wparam.0 as u32, info.mouseData) {
                CALLBACK.with(|cb| {
                    if let Ok(cb) = cb.try_borrow()
                        && let Some(cb) = cb.as_ref()
                    {
                        // A panic must not unwind across the FFI boundary.
                        let _ = catch_unwind(AssertUnwindSafe(|| cb(event)));
                    }
                });
            }
        }
        // SAFETY: forwarding the unmodified arguments, as required for every hook.
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    fn run(callback: MouseCallback, ready: mpsc::Sender<Result<u32, String>>) {
        CALLBACK.with(|cb| *cb.borrow_mut() = Some(callback));
        // SAFETY: standard message-loop Win32 calls on this thread with valid pointers.
        unsafe {
            let mut msg = MSG::default();
            // Force creation of this thread's message queue so PostThreadMessageW can't miss.
            let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);
            let module = GetModuleHandleW(PCWSTR::null()).ok().map(HINSTANCE::from);
            let hook = match SetWindowsHookExW(WH_MOUSE_LL, Some(hook_proc), module, 0) {
                Ok(hook) => hook,
                Err(e) => {
                    let _ = ready.send(Err(format!("SetWindowsHookExW(WH_MOUSE_LL) failed: {e}")));
                    CALLBACK.with(|cb| cb.borrow_mut().take());
                    return;
                }
            };
            let _ = ready.send(Ok(GetCurrentThreadId()));
            drop(ready);
            loop {
                // 0 = WM_QUIT, -1 = error; either way stop. Low-level hook callbacks are
                // delivered while blocked inside GetMessageW.
                let r = GetMessageW(&mut msg, None, 0, 0);
                if r.0 == 0 || r.0 == -1 {
                    break;
                }
            }
            let _ = UnhookWindowsHookEx(hook);
        }
        CALLBACK.with(|cb| cb.borrow_mut().take());
    }

    pub(super) fn start(callback: MouseCallback) -> Result<MouseHook, PlatformError> {
        let (tx, rx) = mpsc::channel();
        let join = std::thread::Builder::new()
            .name("sounder-mouse-hook".into())
            .spawn(move || run(callback, tx))
            .map_err(|e| PlatformError::Os(format!("spawn mouse hook thread: {e}")))?;
        match rx.recv() {
            Ok(Ok(thread_id)) => Ok(MouseHook { thread_id, join: Some(join) }),
            Ok(Err(msg)) => {
                let _ = join.join();
                Err(PlatformError::Os(msg))
            }
            Err(_) => {
                let _ = join.join();
                Err(PlatformError::Os("mouse hook thread exited during start".into()))
            }
        }
    }

    pub(super) fn post_quit(thread_id: u32) {
        // SAFETY: posting a message to a thread id has no memory-safety preconditions.
        unsafe {
            let _ = PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for b in [MouseButton::X1, MouseButton::X2, MouseButton::Middle] {
            assert_eq!(MouseButton::from_name(b.name()), Some(b));
        }
        assert_eq!(MouseButton::from_name("Mouse6"), None);
    }

    #[test]
    fn decode_x_buttons() {
        assert_eq!(decode(WM_XBUTTONDOWN, 1 << 16), Some(MouseEvent { button: MouseButton::X1, pressed: true }));
        assert_eq!(decode(WM_XBUTTONUP, 1 << 16), Some(MouseEvent { button: MouseButton::X1, pressed: false }));
        assert_eq!(decode(WM_XBUTTONDOWN, 2 << 16), Some(MouseEvent { button: MouseButton::X2, pressed: true }));
        assert_eq!(decode(WM_XBUTTONUP, (2 << 16) | 0x1234), Some(MouseEvent { button: MouseButton::X2, pressed: false }));
        assert_eq!(decode(WM_XBUTTONDOWN, 3 << 16), None);
        assert_eq!(decode(WM_XBUTTONDOWN, 0), None);
    }

    #[test]
    fn decode_middle_and_others() {
        assert_eq!(decode(WM_MBUTTONDOWN, 0), Some(MouseEvent { button: MouseButton::Middle, pressed: true }));
        assert_eq!(decode(WM_MBUTTONUP, 0), Some(MouseEvent { button: MouseButton::Middle, pressed: false }));
        assert_eq!(decode(0x0200, 0), None); // WM_MOUSEMOVE
        assert_eq!(decode(0x0201, 0), None); // WM_LBUTTONDOWN
        assert_eq!(decode(0x020A, 120 << 16), None); // WM_MOUSEWHEEL
    }

    #[test]
    fn start_off_windows_is_unsupported() {
        if !cfg!(windows) {
            assert!(matches!(start_mouse_hook(Box::new(|_| {})), Err(PlatformError::Unsupported)));
        }
    }
}
