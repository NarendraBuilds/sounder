//! Accelerator parsing and normalization.
//!
//! Users, the UI and game-bind tables spell shortcuts in many ways (`ctrl+shift+f`,
//! `Control+Shift+KeyF`, `CmdOrCtrl+Shift+F`, `Win+G`, `XButton1`, …). Everything inside the
//! hotkey manager and the conflict checker works on one canonical spelling:
//!
//! * modifiers first, in the fixed order `Control+Alt+Shift+Super`;
//! * then exactly one key with a canonical name (`A`, `1`, `F5`, `Numpad3`, `ArrowUp`,
//!   `Backquote`, `PrintScreen`, `Mouse4`, …).
//!
//! The canonical form is also accepted verbatim by `global-hotkey` (the parser behind
//! `tauri-plugin-global-shortcut`), so it can be registered with the OS as is.

use std::fmt;

/// Canonical names of the mouse buttons handled by the low-level mouse hook.
pub const MOUSE_KEYS: [&str; 3] = ["Mouse4", "Mouse5", "MouseMiddle"];

/// Canonical names used when a modifier is the whole accelerator (game binds such as "Shift = walk").
const MODIFIER_KEYS: [&str; 4] = ["Control", "Alt", "Shift", "Super"];

/// Why an accelerator string could not be understood.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AccelError {
    /// The string is empty or only whitespace.
    #[error("the shortcut is empty")]
    Empty,
    /// Two `+` in a row or a trailing `+`.
    #[error("the shortcut '{0}' has an empty part")]
    EmptyToken(String),
    /// A key name we do not know.
    #[error("unknown key '{0}'")]
    UnknownKey(String),
    /// More than one non-modifier key, or a modifier after the key.
    #[error("the shortcut '{0}' has more than one main key")]
    MultipleKeys(String),
    /// Several modifiers but no main key (`Ctrl+Shift`).
    #[error("the shortcut '{0}' has no main key")]
    MissingKey(String),
    /// Mouse buttons are delivered by the mouse hook, which does not track modifiers.
    #[error("mouse buttons can't be combined with modifier keys")]
    MouseWithModifiers,
}

/// A parsed accelerator.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Accel {
    /// Control (or Command-or-Control on Windows/Linux).
    pub ctrl: bool,
    /// Alt / Option.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// Windows key / Command.
    pub sup: bool,
    /// Canonical key name.
    pub key: String,
}

#[derive(Clone, Copy)]
enum Modifier {
    Ctrl,
    Alt,
    Shift,
    Super,
    CmdOrCtrl,
}

fn modifier(token_upper: &str) -> Option<Modifier> {
    Some(match token_upper {
        "CTRL" | "CONTROL" | "CTL" => Modifier::Ctrl,
        "ALT" | "OPTION" | "OPT" => Modifier::Alt,
        "SHIFT" => Modifier::Shift,
        "SUPER" | "WIN" | "WINDOWS" | "META" | "CMD" | "COMMAND" | "OS" => Modifier::Super,
        "COMMANDORCONTROL" | "COMMANDORCTRL" | "CMDORCTRL" | "CMDORCONTROL" => Modifier::CmdOrCtrl,
        _ => return None,
    })
}

fn modifier_key_name(m: Modifier, mac: bool) -> &'static str {
    match m {
        Modifier::Ctrl => "Control",
        Modifier::Alt => "Alt",
        Modifier::Shift => "Shift",
        Modifier::Super => "Super",
        Modifier::CmdOrCtrl => {
            if mac {
                "Super"
            } else {
                "Control"
            }
        }
    }
}

/// Map a (non-modifier) key token to its canonical name.
pub fn canonical_key(token: &str) -> Option<String> {
    let upper = token.trim().to_uppercase();
    let fixed = match upper.as_str() {
        "`" | "BACKQUOTE" | "GRAVE" | "BACKTICK" => "Backquote",
        "\\" | "BACKSLASH" => "Backslash",
        "[" | "BRACKETLEFT" => "BracketLeft",
        "]" | "BRACKETRIGHT" => "BracketRight",
        "," | "COMMA" => "Comma",
        "=" | "EQUAL" | "EQUALS" => "Equal",
        "-" | "MINUS" => "Minus",
        "." | "PERIOD" => "Period",
        "'" | "QUOTE" | "APOSTROPHE" => "Quote",
        ";" | "SEMICOLON" => "Semicolon",
        "/" | "SLASH" => "Slash",
        "BACKSPACE" | "BACK" => "Backspace",
        "CAPSLOCK" | "CAPS" => "CapsLock",
        "ENTER" | "RETURN" => "Enter",
        "SPACE" | "SPACEBAR" => "Space",
        "TAB" => "Tab",
        "DELETE" | "DEL" => "Delete",
        "END" => "End",
        "HOME" => "Home",
        "INSERT" | "INS" => "Insert",
        "PAGEDOWN" | "PGDN" | "PAGE_DOWN" => "PageDown",
        "PAGEUP" | "PGUP" | "PAGE_UP" => "PageUp",
        "PRINTSCREEN" | "PRINT" | "PRTSC" | "PRTSCN" | "PRTSCR" | "SNAPSHOT" => "PrintScreen",
        "SCROLLLOCK" | "SCROLL" => "ScrollLock",
        "PAUSE" | "PAUSEBREAK" | "BREAK" => "Pause",
        "ARROWDOWN" | "DOWN" => "ArrowDown",
        "ARROWUP" | "UP" => "ArrowUp",
        "ARROWLEFT" | "LEFT" => "ArrowLeft",
        "ARROWRIGHT" | "RIGHT" => "ArrowRight",
        "NUMLOCK" => "NumLock",
        "ESCAPE" | "ESC" => "Escape",
        "NUMPADADD" | "NUMADD" | "NUMPADPLUS" | "NUMPLUS" => "NumpadAdd",
        "NUMPADSUBTRACT" | "NUMSUBTRACT" | "NUMPADMINUS" | "NUMMINUS" => "NumpadSubtract",
        "NUMPADMULTIPLY" | "NUMMULTIPLY" => "NumpadMultiply",
        "NUMPADDIVIDE" | "NUMDIVIDE" => "NumpadDivide",
        "NUMPADDECIMAL" | "NUMDECIMAL" => "NumpadDecimal",
        "NUMPADENTER" | "NUMENTER" => "NumpadEnter",
        "NUMPADEQUAL" | "NUMEQUAL" => "NumpadEqual",
        "AUDIOVOLUMEDOWN" | "VOLUMEDOWN" => "AudioVolumeDown",
        "AUDIOVOLUMEUP" | "VOLUMEUP" => "AudioVolumeUp",
        "AUDIOVOLUMEMUTE" | "VOLUMEMUTE" => "AudioVolumeMute",
        "MEDIAPLAY" => "MediaPlay",
        "MEDIAPAUSE" => "MediaPause",
        "MEDIAPLAYPAUSE" => "MediaPlayPause",
        "MEDIASTOP" => "MediaStop",
        "MEDIATRACKNEXT" | "MEDIANEXTTRACK" | "MEDIANEXT" => "MediaTrackNext",
        "MEDIATRACKPREV" | "MEDIATRACKPREVIOUS" | "MEDIAPREVTRACK" | "MEDIAPREV" => "MediaTrackPrevious",
        "MOUSE4" | "XBUTTON1" | "MOUSEX1" | "MB4" | "MOUSEBACK" => "Mouse4",
        "MOUSE5" | "XBUTTON2" | "MOUSEX2" | "MB5" | "MOUSEFORWARD" => "Mouse5",
        "MOUSEMIDDLE" | "MBUTTON" | "MIDDLECLICK" | "MOUSE3" | "MB3" => "MouseMiddle",
        _ => "",
    };
    if !fixed.is_empty() {
        return Some(fixed.to_string());
    }
    // Letters: `a`, `KeyA`.
    let letter = upper.strip_prefix("KEY").filter(|r| r.len() == 1).unwrap_or(&upper);
    if letter.len() == 1 && letter.as_bytes()[0].is_ascii_uppercase() {
        return Some(letter.to_string());
    }
    // Digits: `1`, `Digit1`.
    let digit = upper.strip_prefix("DIGIT").unwrap_or(&upper);
    if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() {
        return Some(digit.to_string());
    }
    // Numpad digits: `Numpad1`, `Num1`.
    let num = upper.strip_prefix("NUMPAD").or_else(|| upper.strip_prefix("NUM"));
    if let Some(n) = num
        && n.len() == 1
        && n.as_bytes()[0].is_ascii_digit()
    {
        return Some(format!("Numpad{n}"));
    }
    // Function keys F1..F24.
    if let Some(n) = upper.strip_prefix('F')
        && let Ok(v) = n.parse::<u8>()
        && (1..=24).contains(&v)
        && !n.starts_with('0')
    {
        return Some(format!("F{v}"));
    }
    None
}

impl Accel {
    /// Parse `input`. `mac` decides what `CommandOrControl` means (Command on macOS, Control elsewhere).
    pub fn parse(input: &str, mac: bool) -> Result<Accel, AccelError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(AccelError::Empty);
        }
        let tokens: Vec<&str> = trimmed.split('+').map(str::trim).collect();
        if tokens.iter().any(|t| t.is_empty()) {
            return Err(AccelError::EmptyToken(trimmed.to_string()));
        }
        let mut accel = Accel { ctrl: false, alt: false, shift: false, sup: false, key: String::new() };
        let mut key: Option<String> = None;
        let mut last_modifier: Option<Modifier> = None;
        for token in &tokens {
            let upper = token.to_uppercase();
            if let Some(m) = modifier(&upper) {
                if key.is_some() {
                    return Err(AccelError::MultipleKeys(trimmed.to_string()));
                }
                match m {
                    Modifier::Ctrl => accel.ctrl = true,
                    Modifier::Alt => accel.alt = true,
                    Modifier::Shift => accel.shift = true,
                    Modifier::Super => accel.sup = true,
                    Modifier::CmdOrCtrl => {
                        if mac {
                            accel.sup = true;
                        } else {
                            accel.ctrl = true;
                        }
                    }
                }
                last_modifier = Some(m);
                continue;
            }
            if key.is_some() {
                return Err(AccelError::MultipleKeys(trimmed.to_string()));
            }
            key = Some(canonical_key(token).ok_or_else(|| AccelError::UnknownKey((*token).to_string()))?);
        }
        match key {
            Some(k) => {
                accel.key = k;
                if accel.is_mouse() && accel.has_modifiers() {
                    return Err(AccelError::MouseWithModifiers);
                }
                Ok(accel)
            }
            None if tokens.len() == 1 => {
                // A lone modifier: valid as a game bind ("Shift = walk") but never registrable.
                let m = last_modifier.ok_or(AccelError::Empty)?;
                Ok(Accel {
                    ctrl: false,
                    alt: false,
                    shift: false,
                    sup: false,
                    key: modifier_key_name(m, mac).to_string(),
                })
            }
            None => Err(AccelError::MissingKey(trimmed.to_string())),
        }
    }

    /// True when any modifier is held in this accelerator.
    pub fn has_modifiers(&self) -> bool {
        self.ctrl || self.alt || self.shift || self.sup
    }

    /// True for `Mouse4`, `Mouse5` and `MouseMiddle`.
    pub fn is_mouse(&self) -> bool {
        MOUSE_KEYS.contains(&self.key.as_str())
    }

    /// True when the accelerator is a bare modifier (`Shift`), which the OS can't register.
    pub fn is_modifier_only(&self) -> bool {
        !self.has_modifiers() && MODIFIER_KEYS.contains(&self.key.as_str())
    }

    /// Whether this accelerator can be registered as an OS global shortcut.
    pub fn is_os_registrable(&self) -> bool {
        !self.is_mouse() && !self.is_modifier_only()
    }

    /// Canonical string (`Control+Alt+Shift+Super+Key`).
    pub fn canonical(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for Accel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ctrl {
            f.write_str("Control+")?;
        }
        if self.alt {
            f.write_str("Alt+")?;
        }
        if self.shift {
            f.write_str("Shift+")?;
        }
        if self.sup {
            f.write_str("Super+")?;
        }
        f.write_str(&self.key)
    }
}

/// Whether the build target is macOS (decides the meaning of `CommandOrControl`).
pub const fn is_mac() -> bool {
    cfg!(target_os = "macos")
}

/// Normalize `input` to its canonical spelling.
pub fn normalize(input: &str, mac: bool) -> Result<String, AccelError> {
    Accel::parse(input, mac).map(|a| a.canonical())
}

/// [`normalize`] for the current platform.
pub fn normalize_native(input: &str) -> Result<String, AccelError> {
    normalize(input, is_mac())
}

/// True when a canonical accelerator string names a mouse button.
pub fn is_mouse_accel(canonical: &str) -> bool {
    MOUSE_KEYS.contains(&canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> String {
        normalize(s, false).unwrap_or_else(|e| format!("ERR {e}"))
    }

    #[test]
    fn modifier_order_and_aliases() {
        assert_eq!(n("shift+ctrl+f"), "Control+Shift+F");
        assert_eq!(n("Ctrl+Shift+KeyF"), "Control+Shift+F");
        assert_eq!(n("CommandOrControl+Shift+Backspace"), "Control+Shift+Backspace");
        assert_eq!(n("CmdOrCtrl+Alt+1"), "Control+Alt+1");
        assert_eq!(n("Win+G"), "Super+G");
        assert_eq!(n("meta+Alt+r"), "Alt+Super+R");
        assert_eq!(n("Option+Z"), "Alt+Z");
        assert_eq!(n(" Alt + Tab "), "Alt+Tab");
        assert_eq!(n("super+shift+alt+control+delete"), "Control+Alt+Shift+Super+Delete");
    }

    #[test]
    fn command_or_control_on_mac_is_super() {
        assert_eq!(normalize("CommandOrControl+Shift+F", true).as_deref(), Ok("Shift+Super+F"));
        assert_eq!(normalize("Cmd+K", true).as_deref(), Ok("Super+K"));
    }

    #[test]
    fn key_aliases() {
        assert_eq!(n("Digit1"), "1");
        assert_eq!(n("num1"), "Numpad1");
        assert_eq!(n("Numpad0"), "Numpad0");
        assert_eq!(n("esc"), "Escape");
        assert_eq!(n("Up"), "ArrowUp");
        assert_eq!(n("return"), "Enter");
        assert_eq!(n("PgUp"), "PageUp");
        assert_eq!(n("del"), "Delete");
        assert_eq!(n("ins"), "Insert");
        assert_eq!(n("PrtSc"), "PrintScreen");
        assert_eq!(n("`"), "Backquote");
        assert_eq!(n("shift+`"), "Shift+Backquote");
        assert_eq!(n("comma"), "Comma");
        assert_eq!(n("f13"), "F13");
        assert_eq!(n("F24"), "F24");
        assert_eq!(n("capslock"), "CapsLock");
        assert_eq!(n("NumAdd"), "NumpadAdd");
        assert_eq!(n("VolumeUp"), "AudioVolumeUp");
        assert_eq!(n("MediaPrevTrack"), "MediaTrackPrevious");
        assert_eq!(n("space"), "Space");
    }

    #[test]
    fn mouse_buttons() {
        assert_eq!(n("XButton1"), "Mouse4");
        assert_eq!(n("mouse5"), "Mouse5");
        assert_eq!(n("MiddleClick"), "MouseMiddle");
        assert!(is_mouse_accel("Mouse4"));
        assert!(!is_mouse_accel("F4"));
        assert_eq!(normalize("Ctrl+Mouse4", false), Err(AccelError::MouseWithModifiers));
        let a = Accel::parse("Mouse4", false).unwrap();
        assert!(a.is_mouse());
        assert!(!a.is_os_registrable());
    }

    #[test]
    fn modifier_only_is_kept_as_key() {
        let a = Accel::parse("Shift", false).unwrap();
        assert_eq!(a.canonical(), "Shift");
        assert!(a.is_modifier_only());
        assert!(!a.is_os_registrable());
        assert_eq!(n("ctrl"), "Control");
        assert_eq!(n("CmdOrCtrl"), "Control");
        assert_eq!(normalize("CmdOrCtrl", true).as_deref(), Ok("Super"));
    }

    #[test]
    fn errors() {
        assert_eq!(normalize("", false), Err(AccelError::Empty));
        assert_eq!(normalize("   ", false), Err(AccelError::Empty));
        assert!(matches!(normalize("Ctrl++A", false), Err(AccelError::EmptyToken(_))));
        assert!(matches!(normalize("Ctrl+", false), Err(AccelError::EmptyToken(_))));
        assert!(matches!(normalize("Ctrl+Foo", false), Err(AccelError::UnknownKey(k)) if k == "Foo"));
        assert!(matches!(normalize("A+B", false), Err(AccelError::MultipleKeys(_))));
        assert!(matches!(normalize("A+Shift", false), Err(AccelError::MultipleKeys(_))));
        assert!(matches!(normalize("Ctrl+Shift", false), Err(AccelError::MissingKey(_))));
        assert!(matches!(normalize("F0", false), Err(AccelError::UnknownKey(_))));
        assert!(matches!(normalize("F25", false), Err(AccelError::UnknownKey(_))));
        assert!(matches!(normalize("F01", false), Err(AccelError::UnknownKey(_))));
    }

    #[test]
    fn idempotent() {
        for s in ["Control+Alt+Shift+Super+Delete", "Shift+Backquote", "Numpad7", "Mouse5", "Shift", "F12"] {
            assert_eq!(n(s), s);
            assert_eq!(n(&n(s)), s);
        }
    }

    #[test]
    fn registrable_flags() {
        assert!(Accel::parse("CapsLock", false).unwrap().is_os_registrable());
        assert!(Accel::parse("Ctrl+Shift+S", false).unwrap().has_modifiers());
        assert!(!Accel::parse("S", false).unwrap().has_modifiers());
    }
}
