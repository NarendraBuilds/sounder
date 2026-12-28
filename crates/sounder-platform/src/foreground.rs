//! Foreground application detection for game profiles (PRD FR-5.5).
//! Uses only the process image file name — no memory reading, no injection (anti-cheat safe).

/// File name of the foreground window's process, e.g. `VALORANT-Win64-Shipping.exe`.
/// Windows: `GetForegroundWindow` → `GetWindowThreadProcessId` → `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`
/// → `QueryFullProcessImageNameW`. Other platforms: `None`.
///
/// Returns `None` when there is no foreground window or the process can't be queried
/// (e.g. an elevated process while Sounder runs unelevated).
pub fn foreground_process_name() -> Option<String> {
    #[cfg(windows)]
    {
        win::foreground_image_path().and_then(|path| file_name_from_path(&path))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Last path component of a Windows or POSIX path (`C:\Games\VALORANT.exe` → `VALORANT.exe`).
/// Returns `None` for empty input or a path ending in a separator.
pub fn file_name_from_path(path: &str) -> Option<String> {
    let name = path.rsplit(['\\', '/']).next()?.trim();
    if name.is_empty() { None } else { Some(name.to_string()) }
}

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    use windows::core::PWSTR;

    /// Closes the process handle on every exit path.
    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful `OpenProcess` and is closed exactly once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// Full image path of the foreground window's process.
    pub(super) fn foreground_image_path() -> Option<String> {
        // SAFETY: plain Win32 calls with valid out-pointers; every handle is closed by `OwnedHandle`.
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 {
                return None;
            }
            let process = OwnedHandle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
            // Long paths can exceed MAX_PATH; grow up to the NT limit.
            let mut capacity = 512usize;
            loop {
                let mut buf = vec![0u16; capacity];
                let mut len = capacity as u32;
                match QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) {
                    Ok(()) => {
                        let len = (len as usize).min(buf.len());
                        return Some(String::from_utf16_lossy(&buf[..len]));
                    }
                    Err(_) if capacity < 32_768 => capacity *= 4,
                    Err(_) => return None,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_path() {
        assert_eq!(
            file_name_from_path(r"C:\Riot Games\VALORANT\live\ShooterGame\Binaries\Win64\VALORANT-Win64-Shipping.exe").as_deref(),
            Some("VALORANT-Win64-Shipping.exe")
        );
    }

    #[test]
    fn posix_and_bare_names() {
        assert_eq!(file_name_from_path("/usr/bin/cs2").as_deref(), Some("cs2"));
        assert_eq!(file_name_from_path("cs2.exe").as_deref(), Some("cs2.exe"));
        assert_eq!(file_name_from_path(r"C:\mixed/sep\game.exe").as_deref(), Some("game.exe"));
    }

    #[test]
    fn empty_or_trailing_separator() {
        assert_eq!(file_name_from_path(""), None);
        assert_eq!(file_name_from_path(r"C:\Games\"), None);
    }

    #[test]
    fn foreground_never_panics() {
        // On non-Windows this is always None; on Windows it depends on the desktop.
        let name = foreground_process_name();
        if !cfg!(windows) {
            assert!(name.is_none());
        }
    }
}
