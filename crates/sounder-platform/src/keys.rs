//! Synthetic key presses for the optional "auto-press game PTT while a clip plays" feature
//! (PRD FR-3.6). Disabled by default and never used in competitive profiles.
//!
//! Key names follow the Tauri / W3C accelerator vocabulary (`V`, `KeyV`, `F13`, `CapsLock`,
//! `Numpad1`, `Space`, `Shift`, `ArrowUp`, …), matched case-insensitively. Combos such as
//! `Ctrl+Shift+V` are pressed in order and released in reverse order.
//!
//! Games read keyboard input through raw input / DirectInput, which keys off *scan codes*, so
//! injection always sends scan codes (`KEYEVENTF_SCANCODE`). The scan code is taken from the
//! active keyboard layout (`MapVirtualKeyW`) with the US Set-1 table below as the fallback.

use crate::PlatformError;

/// A resolved physical key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeySpec {
    /// Windows virtual-key code (`VK_*`).
    pub vk: u16,
    /// PC/AT Set-1 make code on a US layout; `0` when the key has no plain scan code (Pause).
    pub scan: u16,
    /// Whether the key carries the `E0` prefix (`KEYEVENTF_EXTENDEDKEY`).
    pub extended: bool,
}

const fn key(vk: u16, scan: u16) -> KeySpec {
    KeySpec { vk, scan, extended: false }
}

const fn ext(vk: u16, scan: u16) -> KeySpec {
    KeySpec { vk, scan, extended: true }
}

/// Set-1 scan codes for `A`..=`Z`.
const LETTER_SCANS: [u16; 26] = [
    0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, // A..M
    0x31, 0x18, 0x19, 0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C, // N..Z
];

/// Set-1 scan codes for `0`..=`9` on the main row.
const DIGIT_SCANS: [u16; 10] = [0x0B, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A];

/// Set-1 scan codes for `Numpad0`..=`Numpad9` (NumLock on).
const NUMPAD_SCANS: [u16; 10] = [0x52, 0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49];

/// Set-1 scan codes for `F1`..=`F24`.
const FN_SCANS: [u16; 24] = [
    0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x57, 0x58, // F1..F12
    0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x6B, 0x6C, 0x6D, 0x6E, 0x76, // F13..F24
];

/// Resolve one key name (no `+`). Case-insensitive; surrounding whitespace is ignored.
pub fn parse_key(name: &str) -> Option<KeySpec> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    let lower = lower.as_str();

    // Single characters: letters, digits and US-layout punctuation.
    if let [c] = lower.as_bytes() {
        return single_char(*c);
    }
    // `KeyA` / `DigitN` (W3C `code` names).
    if let Some(rest) = lower.strip_prefix("key")
        && let [c @ b'a'..=b'z'] = rest.as_bytes()
    {
        return single_char(*c);
    }
    if let Some(rest) = lower.strip_prefix("digit")
        && let [c @ b'0'..=b'9'] = rest.as_bytes()
    {
        return single_char(*c);
    }
    // F1..F24.
    if let Some(rest) = lower.strip_prefix('f')
        && let Ok(n) = rest.parse::<u16>()
        && (1..=24).contains(&n)
    {
        return Some(key(0x70 + n - 1, FN_SCANS[usize::from(n - 1)]));
    }
    // Numpad0..9 (also `Num0`).
    if let Some(rest) = lower.strip_prefix("numpad").or_else(|| lower.strip_prefix("num"))
        && let [d @ b'0'..=b'9'] = rest.as_bytes()
    {
        let i = usize::from(d - b'0');
        return Some(key(0x60 + i as u16, NUMPAD_SCANS[i]));
    }

    let spec = match lower {
        "space" => key(0x20, 0x39),
        "enter" | "return" => key(0x0D, 0x1C),
        "tab" => key(0x09, 0x0F),
        "backspace" => key(0x08, 0x0E),
        "escape" | "esc" => key(0x1B, 0x01),
        "capslock" => key(0x14, 0x3A),
        "numlock" => ext(0x90, 0x45),
        "scrolllock" => key(0x91, 0x46),
        "pause" | "break" => key(0x13, 0),
        "printscreen" | "printscr" | "prtsc" => ext(0x2C, 0x37),
        "contextmenu" | "apps" | "menu" => ext(0x5D, 0x5D),

        // Navigation cluster (all E0-prefixed).
        "insert" => ext(0x2D, 0x52),
        "delete" | "del" => ext(0x2E, 0x53),
        "home" => ext(0x24, 0x47),
        "end" => ext(0x23, 0x4F),
        "pageup" => ext(0x21, 0x49),
        "pagedown" => ext(0x22, 0x51),
        "arrowleft" | "left" => ext(0x25, 0x4B),
        "arrowup" | "up" => ext(0x26, 0x48),
        "arrowright" | "right" => ext(0x27, 0x4D),
        "arrowdown" | "down" => ext(0x28, 0x50),

        // Numpad operators.
        "numpadadd" | "numadd" | "numpadplus" => key(0x6B, 0x4E),
        "numpadsubtract" | "numsub" | "numpadminus" => key(0x6D, 0x4A),
        "numpadmultiply" | "nummult" => key(0x6A, 0x37),
        "numpaddivide" | "numdiv" => ext(0x6F, 0x35),
        "numpaddecimal" | "numdec" => key(0x6E, 0x53),
        "numpadenter" => ext(0x0D, 0x1C),

        // Punctuation by W3C code name (US layout positions).
        "minus" => key(0xBD, 0x0C),
        "equal" => key(0xBB, 0x0D),
        "bracketleft" => key(0xDB, 0x1A),
        "bracketright" => key(0xDD, 0x1B),
        "backslash" => key(0xDC, 0x2B),
        "semicolon" => key(0xBA, 0x27),
        "quote" => key(0xDE, 0x28),
        "backquote" => key(0xC0, 0x29),
        "comma" => key(0xBC, 0x33),
        "period" => key(0xBE, 0x34),
        "slash" => key(0xBF, 0x35),
        "intlbackslash" => key(0xE2, 0x56),

        // Modifiers. The generic names map to the left-hand key's scan code.
        "shift" | "shiftleft" | "lshift" => key(0xA0, 0x2A),
        "shiftright" | "rshift" => key(0xA1, 0x36),
        "control" | "ctrl" | "controlleft" | "lctrl" | "commandorcontrol" | "cmdorctrl" | "cmdorcontrol" | "commandorctrl" => {
            key(0xA2, 0x1D)
        }
        "controlright" | "rctrl" => ext(0xA3, 0x1D),
        "alt" | "altleft" | "lalt" | "option" => key(0xA4, 0x38),
        "altright" | "ralt" | "altgr" => ext(0xA5, 0x38),
        "super" | "meta" | "cmd" | "command" | "win" | "windows" | "metaleft" | "superleft" | "lwin" => ext(0x5B, 0x5B),
        "metaright" | "superright" | "rwin" => ext(0x5C, 0x5C),
        _ => return None,
    };
    Some(spec)
}

/// Letters, digits and unshifted US punctuation characters (lower-case input).
fn single_char(c: u8) -> Option<KeySpec> {
    let spec = match c {
        b'a'..=b'z' => key(u16::from(c - b'a') + 0x41, LETTER_SCANS[usize::from(c - b'a')]),
        b'0'..=b'9' => key(u16::from(c), DIGIT_SCANS[usize::from(c - b'0')]),
        b'-' => key(0xBD, 0x0C),
        b'=' => key(0xBB, 0x0D),
        b'[' => key(0xDB, 0x1A),
        b']' => key(0xDD, 0x1B),
        b'\\' => key(0xDC, 0x2B),
        b';' => key(0xBA, 0x27),
        b'\'' => key(0xDE, 0x28),
        b'`' => key(0xC0, 0x29),
        b',' => key(0xBC, 0x33),
        b'.' => key(0xBE, 0x34),
        b'/' => key(0xBF, 0x35),
        _ => return None,
    };
    Some(spec)
}

/// Resolve an accelerator such as `"V"` or `"Ctrl+Shift+F13"` into its keys, in press order.
/// Errors name the first unknown token.
pub fn parse_accelerator(accel: &str) -> Result<Vec<KeySpec>, PlatformError> {
    let mut keys = Vec::new();
    for token in accel.split('+') {
        match parse_key(token) {
            Some(spec) => {
                if !keys.contains(&spec) {
                    keys.push(spec);
                }
            }
            None => return Err(PlatformError::Os(format!("unknown key {token:?} in {accel:?}"))),
        }
    }
    Ok(keys)
}

/// Press (`down = true`) or release a key given in accelerator syntax (`"V"`, `"F13"`, `"CapsLock"`).
/// Windows: `SendInput` with scan codes. Combos (`"Ctrl+V"`) press in order and release in reverse.
///
/// Errors: [`PlatformError::Os`] for an unknown key name or a blocked injection (UIPI);
/// [`PlatformError::Unsupported`] on non-Windows platforms.
pub fn send_key(key: &str, down: bool) -> Result<(), PlatformError> {
    let keys = parse_accelerator(key)?;
    #[cfg(windows)]
    {
        win::send(&keys, down)
    }
    #[cfg(not(windows))]
    {
        let _ = (keys, down);
        Err(PlatformError::Unsupported)
    }
}

#[cfg(windows)]
mod win {
    use super::KeySpec;
    use crate::PlatformError;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE,
        MAPVK_VK_TO_VSC_EX, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
    };

    /// Scan code (and extended flag) for the active layout, falling back to the static table.
    fn layout_scan(spec: KeySpec) -> (u16, bool) {
        // SAFETY: pure table lookup in user32.
        let ex = unsafe { MapVirtualKeyW(u32::from(spec.vk), MAPVK_VK_TO_VSC_EX) };
        let scan = (ex & 0xFF) as u16;
        if scan == 0 {
            return (spec.scan, spec.extended);
        }
        let prefix = ex & 0xFF00;
        (scan, spec.extended || prefix == 0xE000 || prefix == 0xE100)
    }

    fn input_for(spec: KeySpec, down: bool) -> INPUT {
        let (scan, extended) = layout_scan(spec);
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        let (vk, scan) = if scan != 0 {
            flags |= KEYEVENTF_SCANCODE;
            (VIRTUAL_KEY(0), scan)
        } else {
            (VIRTUAL_KEY(spec.vk), 0)
        };
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
        }
    }

    pub(super) fn send(keys: &[KeySpec], down: bool) -> Result<(), PlatformError> {
        let inputs: Vec<INPUT> = if down {
            keys.iter().map(|k| input_for(*k, true)).collect()
        } else {
            keys.iter().rev().map(|k| input_for(*k, false)).collect()
        };
        if inputs.is_empty() {
            return Ok(());
        }
        // SAFETY: `inputs` is a valid slice of fully initialised keyboard INPUTs.
        let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
        if sent as usize == inputs.len() {
            Ok(())
        } else {
            Err(PlatformError::Os(format!(
                "SendInput injected {sent}/{} events: {}",
                inputs.len(),
                windows::core::Error::from_thread()
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_digits() {
        assert_eq!(parse_key("V"), Some(KeySpec { vk: 0x56, scan: 0x2F, extended: false }));
        assert_eq!(parse_key("v"), parse_key("V"));
        assert_eq!(parse_key("KeyV"), parse_key("V"));
        assert_eq!(parse_key("A").map(|k| k.scan), Some(0x1E));
        assert_eq!(parse_key("Z").map(|k| k.scan), Some(0x2C));
        assert_eq!(parse_key("Q").map(|k| (k.vk, k.scan)), Some((0x51, 0x10)));
        assert_eq!(parse_key("1").map(|k| (k.vk, k.scan)), Some((0x31, 0x02)));
        assert_eq!(parse_key("0").map(|k| (k.vk, k.scan)), Some((0x30, 0x0B)));
        assert_eq!(parse_key("Digit5"), parse_key("5"));
    }

    #[test]
    fn function_keys() {
        assert_eq!(parse_key("F1").map(|k| (k.vk, k.scan)), Some((0x70, 0x3B)));
        assert_eq!(parse_key("F11").map(|k| (k.vk, k.scan)), Some((0x7A, 0x57)));
        assert_eq!(parse_key("F12").map(|k| (k.vk, k.scan)), Some((0x7B, 0x58)));
        assert_eq!(parse_key("F13").map(|k| (k.vk, k.scan)), Some((0x7C, 0x64)));
        assert_eq!(parse_key("f23").map(|k| (k.vk, k.scan)), Some((0x86, 0x6E)));
        assert_eq!(parse_key("F24").map(|k| (k.vk, k.scan)), Some((0x87, 0x76)));
        assert_eq!(parse_key("F0"), None);
        assert_eq!(parse_key("F25"), None);
    }

    #[test]
    fn named_keys() {
        assert_eq!(parse_key("CapsLock"), Some(KeySpec { vk: 0x14, scan: 0x3A, extended: false }));
        assert_eq!(parse_key("Space").map(|k| (k.vk, k.scan)), Some((0x20, 0x39)));
        assert_eq!(parse_key("Escape"), parse_key("Esc"));
        assert_eq!(parse_key("Return"), parse_key("Enter"));
        assert_eq!(parse_key("Pause").map(|k| k.scan), Some(0));
        let up = parse_key("ArrowUp").expect("ArrowUp");
        assert!(up.extended);
        assert_eq!(parse_key("Up"), Some(up));
        assert!(parse_key("PageDown").is_some_and(|k| k.extended));
        assert!(parse_key("Delete").is_some_and(|k| k.extended && k.scan == 0x53));
    }

    #[test]
    fn numpad_keys() {
        assert_eq!(parse_key("Numpad1"), Some(KeySpec { vk: 0x61, scan: 0x4F, extended: false }));
        assert_eq!(parse_key("numpad0").map(|k| (k.vk, k.scan)), Some((0x60, 0x52)));
        assert_eq!(parse_key("Num9").map(|k| (k.vk, k.scan)), Some((0x69, 0x49)));
        let enter = parse_key("NumpadEnter").expect("NumpadEnter");
        assert!(enter.extended);
        assert_eq!(enter.vk, 0x0D);
        assert!(!parse_key("Enter").expect("Enter").extended);
        assert!(parse_key("NumpadDivide").is_some_and(|k| k.extended));
        assert!(parse_key("NumpadAdd").is_some_and(|k| !k.extended && k.vk == 0x6B));
    }

    #[test]
    fn modifiers() {
        assert_eq!(parse_key("Shift").map(|k| k.scan), Some(0x2A));
        assert_eq!(parse_key("ShiftRight").map(|k| k.scan), Some(0x36));
        assert_eq!(parse_key("Control"), parse_key("Ctrl"));
        assert_eq!(parse_key("CommandOrControl"), parse_key("Control"));
        assert_eq!(parse_key("CmdOrCtrl"), parse_key("Control"));
        assert!(parse_key("ControlRight").is_some_and(|k| k.extended && k.scan == 0x1D));
        assert_eq!(parse_key("Alt").map(|k| (k.scan, k.extended)), Some((0x38, false)));
        assert_eq!(parse_key("AltRight").map(|k| (k.scan, k.extended)), Some((0x38, true)));
        assert_eq!(parse_key("Super"), parse_key("Meta"));
    }

    #[test]
    fn punctuation() {
        assert_eq!(parse_key("Minus"), parse_key("-"));
        assert_eq!(parse_key("BracketLeft"), parse_key("["));
        assert_eq!(parse_key("Backquote"), parse_key("`"));
        assert_eq!(parse_key("Slash").map(|k| k.scan), Some(0x35));
        assert!(!parse_key("/").expect("slash").extended);
    }

    #[test]
    fn unknown_keys() {
        assert_eq!(parse_key(""), None);
        assert_eq!(parse_key("   "), None);
        assert_eq!(parse_key("NotAKey"), None);
        assert_eq!(parse_key("Key"), None);
        assert_eq!(parse_key("KeyAB"), None);
        assert_eq!(parse_key("é"), None);
        assert!(matches!(send_key("Bogus", true), Err(PlatformError::Os(_))));
    }

    #[test]
    fn accelerators() {
        let keys = parse_accelerator("Ctrl+Shift+V").expect("combo");
        assert_eq!(keys.len(), 3);
        assert_eq!(keys[0], parse_key("Control").expect("ctrl"));
        assert_eq!(keys[2], parse_key("V").expect("v"));
        assert_eq!(parse_accelerator(" alt + f4 ").expect("spaced").len(), 2);
        // Duplicates collapse.
        assert_eq!(parse_accelerator("Ctrl+Control+V").expect("dup").len(), 2);
        assert!(parse_accelerator("Ctrl+").is_err());
        assert!(parse_accelerator("Ctrl+Nope").is_err());
    }

    #[test]
    fn send_on_non_windows_is_unsupported() {
        if !cfg!(windows) {
            assert!(matches!(send_key("V", true), Err(PlatformError::Unsupported)));
        }
    }
}
