//! Foreground application detection for game profiles (PRD FR-5.5).
//! Uses only the process image file name — no memory reading, no injection (anti-cheat safe).

/// File name of the foreground window's process, e.g. `VALORANT-Win64-Shipping.exe`.
/// Windows: `GetForegroundWindow` → `GetWindowThreadProcessId` → `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`
/// → `QueryFullProcessImageNameW`. Other platforms: `None`.
pub fn foreground_process_name() -> Option<String> {
    // STUB
    None
}
