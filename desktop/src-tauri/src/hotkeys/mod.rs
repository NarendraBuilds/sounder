//! Global hotkeys and macros (PRD §6.5).
//!
//! * [`accel`]: accelerator parsing/canonicalization.
//! * [`machines`]: double-tap and chord state machines.
//! * [`bindings`]: live bindings and the pure event [`bindings::Dispatcher`].
//! * [`registrar`]: ordered OS registration on a dedicated thread.
//! * [`macros`]: the cancellable macro executor.
//! * [`validate`]: normalization of hotkeys before they are saved.
//! * [`HotkeyService`]: ties them together: OS / mouse events in, handler calls out.

pub mod accel;
pub mod bindings;
pub mod machines;
pub mod macros;
pub mod registrar;
pub mod tauri_backend;
pub mod validate;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, Weak};

use parking_lot::Mutex;
use sounder_model::{GlobalHotkeySettings, Hotkey, MacroStep, ToastLevel};
use tokio::runtime::Handle;
use tokio::sync::mpsc;

use crate::platform::{MouseCapture, Platform};
use bindings::{Action, Dispatch, Dispatcher, SystemAction, compute_bindings, needs_mouse, os_accelerators};
use registrar::Registrar;

/// Raw input for the hotkey runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyInput {
    /// A canonical accelerator (or mouse button name) was pressed or released.
    Key {
        /// Canonical accelerator.
        accel: String,
        /// Press (`true`) or release.
        pressed: bool,
    },
    /// A chord deadline elapsed.
    ChordTimeout(u64),
}

/// Receives the actions fired by hotkeys. Calls are made from the hotkey task and must return
/// quickly (spawn anything slow).
pub trait HotkeyHandler: Send + Sync + 'static {
    /// A built-in shortcut was pressed or released.
    fn system_action(&self, action: SystemAction, pressed: bool);
    /// A user hotkey was pressed: run its macro.
    fn macro_pressed(&self, hotkey_id: &str, name: &str, steps: Arc<Vec<MacroStep>>);
    /// A user hotkey was released (stops hold-to-play clips it started).
    fn macro_released(&self, hotkey_id: &str, steps: &[MacroStep]);
    /// Show a message to the user.
    fn notify(&self, level: ToastLevel, message: String);
}

/// The hotkey runtime: owns the dispatcher, the registrar handle and the mouse capture.
pub struct HotkeyService {
    tx: mpsc::UnboundedSender<HotkeyInput>,
    rx: Mutex<Option<mpsc::UnboundedReceiver<HotkeyInput>>>,
    registrar: OnceLock<Registrar>,
    handler: OnceLock<Weak<dyn HotkeyHandler>>,
    dispatcher: Mutex<Dispatcher>,
    suspended: AtomicBool,
    wants_mouse: AtomicBool,
    mouse: Mutex<Option<MouseCapture>>,
    mouse_failed: AtomicBool,
    warned: Mutex<Vec<String>>,
    platform: Arc<dyn Platform>,
    rt: Handle,
    mac: bool,
}

impl HotkeyService {
    /// Create the service. Events are processed once [`HotkeyService::start`] is called.
    pub fn new(platform: Arc<dyn Platform>, rt: Handle, mac: bool) -> Arc<Self> {
        let (tx, rx) = mpsc::unbounded_channel();
        Arc::new(Self {
            tx,
            rx: Mutex::new(Some(rx)),
            registrar: OnceLock::new(),
            handler: OnceLock::new(),
            dispatcher: Mutex::new(Dispatcher::new()),
            suspended: AtomicBool::new(false),
            wants_mouse: AtomicBool::new(false),
            mouse: Mutex::new(None),
            mouse_failed: AtomicBool::new(false),
            warned: Mutex::new(Vec::new()),
            platform,
            rt,
            mac,
        })
    }

    /// Sender for raw input (the OS shortcut backend and the mouse hook feed it).
    pub fn input_sender(&self) -> mpsc::UnboundedSender<HotkeyInput> {
        self.tx.clone()
    }

    /// Attach the OS registrar (once).
    pub fn set_registrar(&self, registrar: Registrar) {
        if self.registrar.set(registrar).is_err() {
            tracing::warn!("hotkey registrar already set");
        }
    }

    /// Whether the build uses macOS modifier semantics.
    pub fn is_mac(&self) -> bool {
        self.mac
    }

    /// Start processing input with `handler` (held weakly). Only the first call has an effect.
    pub fn start(self: &Arc<Self>, handler: Weak<dyn HotkeyHandler>) {
        let _ = self.handler.set(handler);
        let Some(mut rx) = self.rx.lock().take() else { return };
        let me = Arc::downgrade(self);
        self.rt.spawn(async move {
            while let Some(input) = rx.recv().await {
                let Some(svc) = me.upgrade() else { break };
                svc.process(input);
            }
        });
    }

    fn handler(&self) -> Option<Arc<dyn HotkeyHandler>> {
        self.handler.get().and_then(Weak::upgrade)
    }

    /// Feed one input event (normally done by the task started in [`HotkeyService::start`]).
    pub fn process(&self, input: HotkeyInput) {
        let now = tokio::time::Instant::now().into_std();
        let dispatch = {
            let mut d = self.dispatcher.lock();
            match input {
                HotkeyInput::Key { accel, pressed } => {
                    if self.suspended.load(Ordering::SeqCst) {
                        return;
                    }
                    d.input(&accel, pressed, now)
                }
                HotkeyInput::ChordTimeout(generation) => d.chord_timeout(generation),
            }
        };
        self.apply(dispatch);
    }

    fn apply(&self, dispatch: Dispatch) {
        if dispatch.is_empty() {
            return;
        }
        if let Some(handler) = self.handler() {
            for (action, pressed) in dispatch.fired {
                match action {
                    Action::System(a) => handler.system_action(a, pressed),
                    Action::Macro { hotkey_id, name, steps } => {
                        if pressed {
                            handler.macro_pressed(&hotkey_id, &name, steps);
                        } else {
                            handler.macro_released(&hotkey_id, &steps);
                        }
                    }
                }
            }
        }
        if let Some(keys) = dispatch.temp_keys
            && let Some(reg) = self.registrar.get()
        {
            reg.set_temp(keys.into_iter().filter(|k| !accel::is_mouse_accel(k)).collect());
        }
        if let Some((deadline, generation)) = dispatch.chord_deadline {
            let tx = self.tx.clone();
            self.rt.spawn(async move {
                tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await;
                let _ = tx.send(HotkeyInput::ChordTimeout(generation));
            });
        }
    }

    /// Rebuild bindings from the hotkey list, the built-in shortcuts and the active profile, and
    /// (re)register OS shortcuts. Registration failures and invalid entries are reported through
    /// the handler (each distinct message once).
    pub fn refresh(&self, hotkeys: &[Hotkey], system: &GlobalHotkeySettings, active_profile: &str) {
        let (bindings, warnings) = compute_bindings(hotkeys, system, active_profile, self.mac);
        let os = os_accelerators(&bindings);
        self.wants_mouse.store(needs_mouse(&bindings), Ordering::SeqCst);
        let released = self.dispatcher.lock().set_bindings(bindings);
        self.apply(released);
        if let Some(reg) = self.registrar.get() {
            let failures = reg.set_permanent(os);
            let weak = self.handler.get().cloned();
            self.rt.spawn(async move {
                let Ok(failures) = failures.await else { return };
                if failures.is_empty() {
                    return;
                }
                if let Some(h) = weak.and_then(|w| w.upgrade()) {
                    let list: Vec<String> = failures.iter().map(|(a, e)| format!("{a} ({e})")).collect();
                    h.notify(
                        ToastLevel::Warning,
                        format!("Some shortcuts could not be registered (another app may be using them): {}", list.join(", ")),
                    );
                }
            });
        }
        self.warn_once(warnings);
        self.update_mouse();
    }

    fn warn_once(&self, warnings: Vec<String>) {
        let fresh: Vec<String> = {
            let mut seen = self.warned.lock();
            let fresh: Vec<String> = warnings.into_iter().filter(|w| !seen.contains(w)).collect();
            seen.extend(fresh.iter().cloned());
            fresh
        };
        if fresh.is_empty() {
            return;
        }
        if let Some(h) = self.handler() {
            for w in fresh {
                h.notify(ToastLevel::Warning, w);
            }
        }
    }

    /// Start or stop the mouse capture to match the bindings and the suspended flag.
    fn update_mouse(&self) {
        let want = self.wants_mouse.load(Ordering::SeqCst) && !self.suspended.load(Ordering::SeqCst);
        let mut slot = self.mouse.lock();
        if !want {
            *slot = None;
            return;
        }
        if slot.is_some() {
            return;
        }
        let tx = self.tx.clone();
        let cb = Box::new(move |name: &'static str, pressed: bool| {
            let _ = tx.send(HotkeyInput::Key { accel: name.to_string(), pressed });
        });
        match self.platform.start_mouse_capture(cb) {
            Ok(capture) => {
                *slot = Some(capture);
                self.mouse_failed.store(false, Ordering::SeqCst);
            }
            Err(e) => {
                drop(slot);
                if !self.mouse_failed.swap(true, Ordering::SeqCst)
                    && let Some(h) = self.handler()
                {
                    h.notify(ToastLevel::Warning, format!("Mouse button hotkeys are unavailable: {e}"));
                }
            }
        }
    }

    /// Whether the mouse capture is running.
    pub fn mouse_active(&self) -> bool {
        self.mouse.lock().is_some()
    }

    /// Suspend (while the UI records a shortcut) or resume all global shortcuts. Held keys are
    /// released so nothing stays stuck (e.g. push-to-talk).
    pub fn set_suspended(&self, suspended: bool) {
        self.suspended.store(suspended, Ordering::SeqCst);
        if suspended {
            let released = self.dispatcher.lock().release_all();
            self.apply(released);
        }
        if let Some(reg) = self.registrar.get() {
            reg.set_suspended(suspended);
        }
        self.update_mouse();
    }

    /// Whether shortcuts are suspended.
    pub fn is_suspended(&self) -> bool {
        self.suspended.load(Ordering::SeqCst)
    }

    /// Ask the OS whether it accepts `accel` (Ok when no registrar is attached).
    pub async fn probe(&self, accel: &str) -> Result<(), String> {
        match self.registrar.get() {
            Some(reg) => reg.probe(accel).await,
            None => Ok(()),
        }
    }

    /// Stop the mouse capture and release held keys (app exit). OS registrations are left to
    /// the plugin's own teardown.
    pub fn shutdown(&self) {
        let released = self.dispatcher.lock().release_all();
        self.apply(released);
        *self.mouse.lock() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::registrar::tests::FakeBackend;
    use super::*;
    use crate::platform::tests::FakePlatform;
    use sounder_model::Trigger;
    use std::time::Duration;

    #[derive(Default)]
    struct Rec {
        log: Mutex<Vec<String>>,
    }

    impl HotkeyHandler for Rec {
        fn system_action(&self, action: SystemAction, pressed: bool) {
            self.log.lock().push(format!("{action:?}:{pressed}"));
        }
        fn macro_pressed(&self, hotkey_id: &str, _name: &str, steps: Arc<Vec<MacroStep>>) {
            self.log.lock().push(format!("press:{hotkey_id}:{}", steps.len()));
        }
        fn macro_released(&self, hotkey_id: &str, _steps: &[MacroStep]) {
            self.log.lock().push(format!("release:{hotkey_id}"));
        }
        fn notify(&self, level: ToastLevel, message: String) {
            self.log.lock().push(format!("notify:{level:?}:{message}"));
        }
    }

    fn hk(id: &str, trigger: Trigger) -> Hotkey {
        Hotkey {
            id: id.into(),
            name: id.into(),
            enabled: true,
            profile_id: None,
            trigger,
            steps: vec![MacroStep::PlayClip { clip_id: "c_1".into() }],
        }
    }

    fn system() -> GlobalHotkeySettings {
        GlobalHotkeySettings {
            push_to_talk: Some("F13".into()),
            panic: Some("Control+Shift+Backspace".into()),
            toggle_fx: None,
            stop_all: None,
            toggle_mic_mute: None,
            ab_compare: None,
            auto_press_game_ptt: None,
        }
    }

    fn key(accel: &str, pressed: bool) -> HotkeyInput {
        HotkeyInput::Key { accel: accel.into(), pressed }
    }

    struct Fixture {
        svc: Arc<HotkeyService>,
        rec: Arc<Rec>,
        backend: FakeBackend,
        platform: Arc<FakePlatform>,
    }

    fn fixture(mouse_ok: bool) -> Fixture {
        let platform = Arc::new(FakePlatform { mouse_ok, ..Default::default() });
        let svc = HotkeyService::new(platform.clone(), Handle::current(), false);
        let backend = FakeBackend::default();
        svc.set_registrar(Registrar::spawn(Box::new(backend.clone())).unwrap_or_else(|e| panic!("{e}")));
        let rec = Arc::new(Rec::default());
        let weak: Weak<dyn HotkeyHandler> = Arc::downgrade(&(rec.clone() as Arc<dyn HotkeyHandler>));
        svc.start(weak);
        Fixture { svc, rec, backend, platform }
    }

    async fn settle() {
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn press_release_reach_handler_and_os_registration_happens() {
        let f = fixture(false);
        f.svc.refresh(&[hk("hk_1", Trigger::Shortcut { accelerator: "ctrl+alt+1".into() })], &system(), "pr_default");
        let tx = f.svc.input_sender();
        tx.send(key("F13", true)).unwrap_or(());
        tx.send(key("Control+Alt+1", true)).unwrap_or(());
        tx.send(key("Control+Alt+1", false)).unwrap_or(());
        tx.send(key("F13", false)).unwrap_or(());
        settle().await;
        assert_eq!(
            f.rec.log.lock().clone(),
            vec!["PushToTalk:true", "press:hk_1:1", "release:hk_1", "PushToTalk:false"]
        );
        let registered = f.backend.registered.lock().clone();
        assert!(registered.contains("F13") && registered.contains("Control+Alt+1"));
        assert!(registered.contains("Control+Shift+Backspace"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn registration_failures_and_invalid_entries_are_notified_once() {
        let f = fixture(false);
        f.backend.taken.lock().insert("F13".into());
        let bad = hk("hk_bad", Trigger::Shortcut { accelerator: "Ctrl+Nope".into() });
        f.svc.refresh(std::slice::from_ref(&bad), &system(), "pr_default");
        settle().await;
        f.svc.refresh(std::slice::from_ref(&bad), &system(), "pr_default");
        settle().await;
        let log = f.rec.log.lock().clone();
        let invalid = log.iter().filter(|l| l.contains("hk_bad")).count();
        assert_eq!(invalid, 1, "{log:?}");
        assert!(log.iter().any(|l| l.contains("could not be registered") && l.contains("F13")), "{log:?}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn suspend_releases_held_keys_and_ignores_input() {
        let f = fixture(false);
        f.svc.refresh(&[], &system(), "pr_default");
        let tx = f.svc.input_sender();
        tx.send(key("F13", true)).unwrap_or(());
        settle().await;
        f.svc.set_suspended(true);
        assert!(f.svc.is_suspended());
        tx.send(key("F13", true)).unwrap_or(());
        settle().await;
        assert_eq!(f.rec.log.lock().clone(), vec!["PushToTalk:true", "PushToTalk:false"]);
        assert!(f.backend.registered.lock().is_empty());
        f.svc.set_suspended(false);
        settle().await;
        assert!(f.backend.registered.lock().contains("F13"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn chord_registers_temp_keys_and_times_out() {
        let f = fixture(false);
        let chord = hk("hk_c", Trigger::Chord { leader: "Control+K".into(), key: "1".into(), timeout_ms: 300 });
        f.svc.refresh(&[chord], &system(), "pr_default");
        let tx = f.svc.input_sender();
        tx.send(key("Control+K", true)).unwrap_or(());
        tx.send(key("Control+K", false)).unwrap_or(());
        settle().await;
        assert!(f.backend.registered.lock().contains("1"));
        tokio::time::sleep(Duration::from_millis(450)).await;
        settle().await;
        assert!(!f.backend.registered.lock().contains("1"));
        // Leader then key fires the macro.
        tx.send(key("Control+K", true)).unwrap_or(());
        tx.send(key("Control+K", false)).unwrap_or(());
        tx.send(key("1", true)).unwrap_or(());
        tx.send(key("1", false)).unwrap_or(());
        settle().await;
        let log = f.rec.log.lock().clone();
        assert_eq!(log, vec!["press:hk_c:1", "release:hk_c"]);
        assert!(!f.backend.registered.lock().contains("1"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mouse_capture_follows_bindings() {
        let f = fixture(true);
        let mouse = hk("hk_m", Trigger::Shortcut { accelerator: "Mouse4".into() });
        f.svc.refresh(std::slice::from_ref(&mouse), &system(), "pr_default");
        assert!(f.svc.mouse_active());
        assert!(!f.backend.registered.lock().contains("Mouse4"));
        // The platform callback feeds the dispatcher.
        let cb = f.platform.mouse_callback.lock().take();
        if let Some(cb) = cb {
            cb("Mouse4", true);
            cb("Mouse4", false);
        }
        settle().await;
        assert_eq!(f.rec.log.lock().clone(), vec!["press:hk_m:1", "release:hk_m"]);
        f.svc.set_suspended(true);
        assert!(!f.svc.mouse_active());
        f.svc.set_suspended(false);
        assert!(f.svc.mouse_active());
        f.svc.refresh(&[], &system(), "pr_default");
        assert!(!f.svc.mouse_active());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mouse_failure_is_reported_once() {
        let f = fixture(false);
        let mouse = hk("hk_m", Trigger::Shortcut { accelerator: "Mouse5".into() });
        f.svc.refresh(std::slice::from_ref(&mouse), &system(), "pr_default");
        f.svc.refresh(std::slice::from_ref(&mouse), &system(), "pr_default");
        settle().await;
        let log = f.rec.log.lock().clone();
        assert_eq!(log.iter().filter(|l| l.contains("Mouse button hotkeys")).count(), 1, "{log:?}");
        assert!(!f.svc.mouse_active());
    }

    #[tokio::test]
    async fn probe_without_registrar_is_ok() {
        let svc = HotkeyService::new(Arc::new(FakePlatform::default()), Handle::current(), false);
        assert!(svc.probe("F1").await.is_ok());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn probe_reports_os_refusal() {
        let f = fixture(false);
        f.backend.taken.lock().insert("Control+Alt+9".into());
        assert!(f.svc.probe("Control+Alt+9").await.is_err());
        assert!(f.svc.probe("Control+Alt+8").await.is_ok());
    }
}
