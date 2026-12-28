//! Turning hotkey definitions into live bindings, and dispatching key events to them.
//!
//! [`compute_bindings`] merges the user's hotkeys (global ones plus those of the active
//! profile) with the built-in shortcuts from `settings.hotkeys`. [`Dispatcher`] is the pure
//! event router: it receives canonical press/release events (from the OS shortcut plugin or the
//! mouse hook) and returns which actions fire, which temporary chord keys must be registered,
//! and when a chord times out.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sounder_model::{GlobalHotkeySettings, Hotkey, MacroStep, Trigger};

use super::accel::Accel;
use super::machines::{ChordDef, ChordMachine, ChordPress, DoubleTap};

/// Built-in shortcuts configured in settings (PRD §6.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemAction {
    /// Hold to open the Sounder voice gate.
    PushToTalk,
    /// Stop everything, bypass FX, cancel macros. Highest priority.
    Panic,
    /// Toggle voice effects.
    ToggleFx,
    /// Stop all clips.
    StopAll,
    /// Toggle the microphone mute.
    ToggleMicMute,
    /// Hold to hear the dry voice.
    AbCompare,
}

impl SystemAction {
    /// Human readable label used in conflict messages and toasts.
    pub fn label(self) -> &'static str {
        match self {
            SystemAction::PushToTalk => "push-to-talk",
            SystemAction::Panic => "panic",
            SystemAction::ToggleFx => "toggle voice FX",
            SystemAction::StopAll => "stop all sounds",
            SystemAction::ToggleMicMute => "toggle mic mute",
            SystemAction::AbCompare => "A/B compare",
        }
    }

    /// The configured accelerator for this action, if any.
    pub fn accelerator(self, s: &GlobalHotkeySettings) -> Option<&str> {
        let v = match self {
            SystemAction::PushToTalk => &s.push_to_talk,
            SystemAction::Panic => &s.panic,
            SystemAction::ToggleFx => &s.toggle_fx,
            SystemAction::StopAll => &s.stop_all,
            SystemAction::ToggleMicMute => &s.toggle_mic_mute,
            SystemAction::AbCompare => &s.ab_compare,
        };
        v.as_deref().map(str::trim).filter(|a| !a.is_empty())
    }

    /// All built-in actions, panic first.
    pub const ALL: [SystemAction; 6] = [
        SystemAction::Panic,
        SystemAction::PushToTalk,
        SystemAction::ToggleFx,
        SystemAction::StopAll,
        SystemAction::ToggleMicMute,
        SystemAction::AbCompare,
    ];
}

/// What a binding does.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// A built-in shortcut.
    System(SystemAction),
    /// A user hotkey running a macro.
    Macro {
        /// Hotkey id.
        hotkey_id: String,
        /// Hotkey name (for logs/toasts).
        name: String,
        /// Steps to run on press.
        steps: Arc<Vec<MacroStep>>,
    },
}

/// A trigger with canonical accelerators.
#[derive(Debug, Clone, PartialEq)]
pub enum BoundTrigger {
    /// Fires on press (and release).
    Press(String),
    /// Fires on the second press within `window`.
    DoubleTap {
        /// Canonical accelerator.
        accel: String,
        /// Max delay between the taps.
        window: Duration,
    },
    /// Leader then key within `timeout`.
    Chord {
        /// Canonical leader.
        leader: String,
        /// Canonical second key.
        key: String,
        /// Window for the second key.
        timeout: Duration,
    },
}

/// One live binding.
#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    /// When it fires.
    pub trigger: BoundTrigger,
    /// What it does.
    pub action: Action,
}

/// Default and limits for double-tap windows (ms).
pub const DOUBLE_TAP_MIN_MS: u32 = 100;
/// Upper bound for double-tap windows (ms).
pub const DOUBLE_TAP_MAX_MS: u32 = 2_000;
/// Lower bound for chord timeouts (ms).
pub const CHORD_MIN_MS: u32 = 200;
/// Upper bound for chord timeouts (ms).
pub const CHORD_MAX_MS: u32 = 5_000;

fn canon(raw: &str, mac: bool, what: &str, warnings: &mut Vec<String>) -> Option<String> {
    match Accel::parse(raw, mac) {
        Ok(a) if a.is_modifier_only() => {
            warnings.push(format!("{what}: '{raw}' is a modifier key and can't be used alone"));
            None
        }
        Ok(a) => Some(a.canonical()),
        Err(e) => {
            warnings.push(format!("{what}: {e}"));
            None
        }
    }
}

/// Convert a user trigger to its canonical bound form (`None` + warning when invalid).
pub fn bind_trigger(trigger: &Trigger, mac: bool, what: &str, warnings: &mut Vec<String>) -> Option<BoundTrigger> {
    match trigger {
        Trigger::Shortcut { accelerator } => canon(accelerator, mac, what, warnings).map(BoundTrigger::Press),
        Trigger::DoubleTap { accelerator, window_ms } => {
            canon(accelerator, mac, what, warnings).map(|accel| BoundTrigger::DoubleTap {
                accel,
                window: Duration::from_millis(u64::from((*window_ms).clamp(DOUBLE_TAP_MIN_MS, DOUBLE_TAP_MAX_MS))),
            })
        }
        Trigger::Chord { leader, key, timeout_ms } => {
            let l = canon(leader, mac, what, warnings)?;
            let k = canon(key, mac, what, warnings)?;
            Some(BoundTrigger::Chord {
                leader: l,
                key: k,
                timeout: Duration::from_millis(u64::from((*timeout_ms).clamp(CHORD_MIN_MS, CHORD_MAX_MS))),
            })
        }
    }
}

/// Whether a hotkey belongs to the given active profile (global hotkeys always do).
pub fn hotkey_active_in(hotkey: &Hotkey, active_profile: &str) -> bool {
    hotkey.profile_id.as_deref().is_none_or(|p| p == active_profile)
}

/// Build the live binding list. Returns the bindings and human-readable warnings for entries
/// that could not be parsed.
pub fn compute_bindings(
    hotkeys: &[Hotkey],
    system: &GlobalHotkeySettings,
    active_profile: &str,
    mac: bool,
) -> (Vec<Binding>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut out = Vec::new();
    for action in SystemAction::ALL {
        if let Some(raw) = action.accelerator(system)
            && let Some(accel) = canon(raw, mac, &format!("Sounder {} shortcut", action.label()), &mut warnings)
        {
            out.push(Binding { trigger: BoundTrigger::Press(accel), action: Action::System(action) });
        }
    }
    for hk in hotkeys.iter().filter(|h| h.enabled && hotkey_active_in(h, active_profile)) {
        let what = format!("Hotkey '{}'", hk.name);
        if let Some(trigger) = bind_trigger(&hk.trigger, mac, &what, &mut warnings) {
            out.push(Binding {
                trigger,
                action: Action::Macro { hotkey_id: hk.id.clone(), name: hk.name.clone(), steps: Arc::new(hk.steps.clone()) },
            });
        }
    }
    (out, warnings)
}

/// Accelerators that must be registered with the OS permanently (mouse buttons excluded).
pub fn os_accelerators(bindings: &[Binding]) -> BTreeSet<String> {
    bindings
        .iter()
        .map(|b| match &b.trigger {
            BoundTrigger::Press(a) | BoundTrigger::DoubleTap { accel: a, .. } => a.as_str(),
            BoundTrigger::Chord { leader, .. } => leader.as_str(),
        })
        .filter(|a| !super::accel::is_mouse_accel(a))
        .map(str::to_string)
        .collect()
}

/// Whether any binding needs the low-level mouse hook.
pub fn needs_mouse(bindings: &[Binding]) -> bool {
    bindings.iter().any(|b| match &b.trigger {
        BoundTrigger::Press(a) | BoundTrigger::DoubleTap { accel: a, .. } => super::accel::is_mouse_accel(a),
        BoundTrigger::Chord { leader, key, .. } => {
            super::accel::is_mouse_accel(leader) || super::accel::is_mouse_accel(key)
        }
    })
}

/// Result of feeding one event to the [`Dispatcher`].
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Dispatch {
    /// Actions to perform: `(action, pressed)`. Release entries mirror earlier presses.
    pub fired: Vec<(Action, bool)>,
    /// `Some(keys)` replaces the set of temporarily registered chord keys (empty = clear).
    pub temp_keys: Option<Vec<String>>,
    /// A chord armed: schedule `chord_timeout(generation)` at this instant.
    pub chord_deadline: Option<(Instant, u64)>,
}

impl Dispatch {
    /// True when nothing happened.
    pub fn is_empty(&self) -> bool {
        self.fired.is_empty() && self.temp_keys.is_none() && self.chord_deadline.is_none()
    }
}

/// Routes canonical key events to bindings.
#[derive(Debug, Default)]
pub struct Dispatcher {
    bindings: Vec<Binding>,
    chord_defs: Vec<ChordDef>,
    chord_binding: Vec<usize>,
    chord: ChordMachine,
    taps: DoubleTap,
    /// Keys currently held → actions fired by their press (released on key up).
    held: HashMap<String, Vec<Action>>,
}

impl Dispatcher {
    /// Create a dispatcher with no bindings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Current bindings.
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// Replace the bindings. Keys still held are released (their release actions are returned)
    /// and any pending chord is cancelled.
    pub fn set_bindings(&mut self, bindings: Vec<Binding>) -> Dispatch {
        let mut out = self.release_all();
        self.chord_defs.clear();
        self.chord_binding.clear();
        for (i, b) in bindings.iter().enumerate() {
            if let BoundTrigger::Chord { leader, key, timeout } = &b.trigger {
                self.chord_defs.push(ChordDef { leader: leader.clone(), key: key.clone(), timeout: *timeout });
                self.chord_binding.push(i);
            }
        }
        self.bindings = bindings;
        self.taps.reset();
        if out.temp_keys.is_none() && self.chord.disarm() {
            out.temp_keys = Some(Vec::new());
        }
        out
    }

    /// Release every held key (used when suspending hotkeys or replacing bindings).
    pub fn release_all(&mut self) -> Dispatch {
        let mut out = Dispatch::default();
        for (_, actions) in self.held.drain() {
            out.fired.extend(actions.into_iter().map(|a| (a, false)));
        }
        if self.chord.disarm() {
            out.temp_keys = Some(Vec::new());
        }
        out
    }

    /// Feed a press or release of a canonical accelerator.
    pub fn input(&mut self, accel: &str, pressed: bool, now: Instant) -> Dispatch {
        if pressed { self.press(accel, now) } else { self.release(accel) }
    }

    fn press(&mut self, accel: &str, now: Instant) -> Dispatch {
        let mut out = Dispatch::default();
        if self.held.contains_key(accel) {
            // OS auto-repeat or a duplicate event: ignore.
            return out;
        }
        // Panic has the highest priority and can't be overridden: it fires alone.
        if let Some(b) = self.bindings.iter().find(|b| {
            b.action == Action::System(SystemAction::Panic) && b.trigger == BoundTrigger::Press(accel.to_string())
        }) {
            let action = b.action.clone();
            out.fired.push((action.clone(), true));
            if self.chord.disarm() {
                out.temp_keys = Some(Vec::new());
            }
            self.held.insert(accel.to_string(), vec![action]);
            return out;
        }
        match self.chord.press(accel, now, &self.chord_defs) {
            ChordPress::Fire(def) => {
                let action = self.bindings[self.chord_binding[def]].action.clone();
                out.fired.push((action.clone(), true));
                out.temp_keys = Some(Vec::new());
                self.held.insert(accel.to_string(), vec![action]);
                return out;
            }
            ChordPress::Armed { keys, deadline, generation } => {
                out.temp_keys = Some(keys);
                out.chord_deadline = Some((deadline, generation));
            }
            ChordPress::Disarmed => out.temp_keys = Some(Vec::new()),
            ChordPress::Pass => {}
        }
        let mut fired = Vec::new();
        for (i, b) in self.bindings.iter().enumerate() {
            match &b.trigger {
                BoundTrigger::Press(a) if a == accel => fired.push(b.action.clone()),
                BoundTrigger::DoubleTap { accel: a, window } if a == accel => {
                    if self.taps.press(i, *window, now) {
                        fired.push(b.action.clone());
                    }
                }
                _ => {}
            }
        }
        out.fired.extend(fired.iter().cloned().map(|a| (a, true)));
        self.held.insert(accel.to_string(), fired);
        out
    }

    fn release(&mut self, accel: &str) -> Dispatch {
        let mut out = Dispatch::default();
        if let Some(actions) = self.held.remove(accel) {
            out.fired.extend(actions.into_iter().map(|a| (a, false)));
        }
        out
    }

    /// A scheduled chord timeout elapsed.
    pub fn chord_timeout(&mut self, generation: u64) -> Dispatch {
        let mut out = Dispatch::default();
        if self.chord.timeout(generation) {
            out.temp_keys = Some(Vec::new());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sounder_model::{MacroStep, Trigger};

    fn hk(id: &str, profile: Option<&str>, trigger: Trigger) -> Hotkey {
        Hotkey {
            id: id.into(),
            name: format!("hk {id}"),
            enabled: true,
            profile_id: profile.map(str::to_string),
            trigger,
            steps: vec![MacroStep::PlayClip { clip_id: format!("c_{id}") }],
        }
    }

    fn shortcut(a: &str) -> Trigger {
        Trigger::Shortcut { accelerator: a.into() }
    }

    fn no_system() -> GlobalHotkeySettings {
        GlobalHotkeySettings {
            push_to_talk: None,
            panic: None,
            toggle_fx: None,
            stop_all: None,
            toggle_mic_mute: None,
            ab_compare: None,
            auto_press_game_ptt: None,
        }
    }

    fn macro_id(a: &Action) -> &str {
        match a {
            Action::Macro { hotkey_id, .. } => hotkey_id,
            Action::System(s) => s.label(),
        }
    }

    #[test]
    fn compute_includes_global_and_active_profile_only() {
        let hotkeys = vec![
            hk("a", None, shortcut("ctrl+1")),
            hk("b", Some("pr_valorant"), shortcut("ctrl+2")),
            hk("c", Some("pr_cs2"), shortcut("ctrl+3")),
            Hotkey { enabled: false, ..hk("d", None, shortcut("ctrl+4")) },
        ];
        let (b, w) = compute_bindings(&hotkeys, &no_system(), "pr_valorant", false);
        assert!(w.is_empty());
        let ids: Vec<&str> = b.iter().map(|b| macro_id(&b.action)).collect();
        assert_eq!(ids, vec!["a", "b"]);
        assert_eq!(b[0].trigger, BoundTrigger::Press("Control+1".into()));
    }

    #[test]
    fn compute_system_bindings_from_defaults() {
        let (b, w) = compute_bindings(&[], &GlobalHotkeySettings::default(), "pr_default", false);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(b[0].action, Action::System(SystemAction::Panic));
        assert_eq!(b[0].trigger, BoundTrigger::Press("Control+Shift+Backspace".into()));
        assert!(b.iter().any(|x| x.action == Action::System(SystemAction::PushToTalk)
            && x.trigger == BoundTrigger::Press("CapsLock".into())));
        assert_eq!(b.len(), 5);
        let os = os_accelerators(&b);
        assert!(os.contains("Control+Shift+F"));
        assert!(!needs_mouse(&b));
    }

    #[test]
    fn compute_reports_invalid_and_clamps() {
        let hotkeys = vec![
            hk("bad", None, shortcut("ctrl+nope")),
            hk("mod", None, shortcut("Shift")),
            hk("dt", None, Trigger::DoubleTap { accelerator: "F7".into(), window_ms: 5 }),
            hk("ch", None, Trigger::Chord { leader: "ctrl+k".into(), key: "Mouse4".into(), timeout_ms: 99_999 }),
        ];
        let (b, w) = compute_bindings(&hotkeys, &no_system(), "pr_default", false);
        assert_eq!(w.len(), 2);
        assert_eq!(b.len(), 2);
        assert_eq!(
            b[0].trigger,
            BoundTrigger::DoubleTap { accel: "F7".into(), window: Duration::from_millis(u64::from(DOUBLE_TAP_MIN_MS)) }
        );
        assert_eq!(
            b[1].trigger,
            BoundTrigger::Chord {
                leader: "Control+K".into(),
                key: "Mouse4".into(),
                timeout: Duration::from_millis(u64::from(CHORD_MAX_MS))
            }
        );
        assert!(needs_mouse(&b));
        let os = os_accelerators(&b);
        assert_eq!(os.into_iter().collect::<Vec<_>>(), vec!["Control+K".to_string(), "F7".to_string()]);
    }

    #[test]
    fn mouse_bindings_are_not_os_registered() {
        let (b, _) = compute_bindings(&[hk("m", None, shortcut("XButton2"))], &no_system(), "x", false);
        assert!(needs_mouse(&b));
        assert!(os_accelerators(&b).is_empty());
    }

    fn dispatcher(hotkeys: &[Hotkey], system: &GlobalHotkeySettings) -> Dispatcher {
        let (b, _) = compute_bindings(hotkeys, system, "pr_default", false);
        let mut d = Dispatcher::new();
        d.set_bindings(b);
        d
    }

    #[test]
    fn press_and_release_mirror() {
        let mut s = no_system();
        s.push_to_talk = Some("CapsLock".into());
        let mut d = dispatcher(&[], &s);
        let t = Instant::now();
        let p = d.input("CapsLock", true, t);
        assert_eq!(p.fired, vec![(Action::System(SystemAction::PushToTalk), true)]);
        // Auto-repeat ignored.
        assert!(d.input("CapsLock", true, t).is_empty());
        let r = d.input("CapsLock", false, t);
        assert_eq!(r.fired, vec![(Action::System(SystemAction::PushToTalk), false)]);
        assert!(d.input("CapsLock", false, t).is_empty());
    }

    #[test]
    fn panic_fires_alone() {
        let mut s = no_system();
        s.panic = Some("F9".into());
        let mut d = dispatcher(&[hk("a", None, shortcut("F9"))], &s);
        let out = d.input("F9", true, Instant::now());
        assert_eq!(out.fired, vec![(Action::System(SystemAction::Panic), true)]);
    }

    #[test]
    fn panic_cancels_armed_chord() {
        let mut s = no_system();
        s.panic = Some("F9".into());
        let chord = Trigger::Chord { leader: "Control+K".into(), key: "1".into(), timeout_ms: 1000 };
        let mut d = dispatcher(&[hk("c", None, chord)], &s);
        let t = Instant::now();
        let armed = d.input("Control+K", true, t);
        assert_eq!(armed.temp_keys, Some(vec!["1".to_string()]));
        d.input("Control+K", false, t);
        let out = d.input("F9", true, t);
        assert_eq!(out.temp_keys, Some(vec![]));
        d.input("F9", false, t);
        assert!(d.input("1", true, t).fired.is_empty());
    }

    #[test]
    fn double_tap_dispatch() {
        let dt = Trigger::DoubleTap { accelerator: "F8".into(), window_ms: 300 };
        let mut d = dispatcher(&[hk("dt", None, dt)], &no_system());
        let t = Instant::now();
        assert!(d.input("F8", true, t).fired.is_empty());
        d.input("F8", false, t);
        let second = d.input("F8", true, t + Duration::from_millis(150));
        assert_eq!(second.fired.len(), 1);
        assert_eq!(macro_id(&second.fired[0].0), "dt");
        let rel = d.input("F8", false, t + Duration::from_millis(200));
        assert_eq!(rel.fired.len(), 1);
        assert!(!rel.fired[0].1);
    }

    #[test]
    fn chord_dispatch_flow() {
        let chord = Trigger::Chord { leader: "ctrl+k".into(), key: "2".into(), timeout_ms: 800 };
        let plain = hk("p", None, shortcut("2"));
        let mut d = dispatcher(&[hk("c", None, chord), plain], &no_system());
        let t = Instant::now();
        let armed = d.input("Control+K", true, t);
        assert!(armed.fired.is_empty());
        assert_eq!(armed.temp_keys, Some(vec!["2".to_string()]));
        let (deadline, generation) = armed.chord_deadline.unwrap();
        assert_eq!(deadline, t + Duration::from_millis(800));
        d.input("Control+K", false, t);
        // Second key fires the chord and is consumed (the plain "2" binding does not fire).
        let fire = d.input("2", true, t + Duration::from_millis(100));
        assert_eq!(fire.fired.len(), 1);
        assert_eq!(macro_id(&fire.fired[0].0), "c");
        assert_eq!(fire.temp_keys, Some(vec![]));
        let rel = d.input("2", false, t + Duration::from_millis(120));
        assert_eq!(rel.fired.len(), 1);
        // Timeout for the old generation is a no-op now.
        assert!(d.chord_timeout(generation).is_empty());
        // Without the leader, "2" is the plain binding.
        let plain = d.input("2", true, t + Duration::from_millis(200));
        assert_eq!(macro_id(&plain.fired[0].0), "p");
    }

    #[test]
    fn chord_timeout_clears_temp_keys() {
        let chord = Trigger::Chord { leader: "ctrl+k".into(), key: "2".into(), timeout_ms: 800 };
        let mut d = dispatcher(&[hk("c", None, chord)], &no_system());
        let t = Instant::now();
        let armed = d.input("Control+K", true, t);
        let (_, generation) = armed.chord_deadline.unwrap();
        let out = d.chord_timeout(generation);
        assert_eq!(out.temp_keys, Some(vec![]));
        assert!(d.input("2", true, t).fired.is_empty());
    }

    #[test]
    fn set_bindings_releases_held_keys() {
        let mut s = no_system();
        s.push_to_talk = Some("CapsLock".into());
        let mut d = dispatcher(&[], &s);
        d.input("CapsLock", true, Instant::now());
        let out = d.set_bindings(Vec::new());
        assert_eq!(out.fired, vec![(Action::System(SystemAction::PushToTalk), false)]);
        assert!(d.bindings().is_empty());
    }

    #[test]
    fn release_all_after_suspend() {
        let mut d = dispatcher(&[hk("a", None, shortcut("F2")), hk("b", None, shortcut("F3"))], &no_system());
        let t = Instant::now();
        d.input("F2", true, t);
        d.input("F3", true, t);
        let out = d.release_all();
        assert_eq!(out.fired.len(), 2);
        assert!(out.fired.iter().all(|(_, p)| !p));
        assert!(d.input("F2", false, t).is_empty());
    }
}
