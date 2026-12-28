//! Ordered OS shortcut registration on a dedicated thread.
//!
//! `tauri-plugin-global-shortcut` performs every (un)registration on the main thread and blocks
//! the caller until it is done, so registration must never happen while holding app locks and
//! must never be issued from the main thread while another thread waits on it. The registrar
//! owns the set of OS registrations and applies requests strictly in order:
//!
//! * the *permanent* set (bindings of the active profile + built-in shortcuts),
//! * the *temporary* set (second keys of an armed chord),
//! * a *suspended* flag (while the UI records a new shortcut),
//! * probes ("would the OS accept this accelerator?") for `save_hotkey`/conflict checks.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc;
use std::thread;

use tokio::sync::oneshot;

/// Something that can register OS global shortcuts (the Tauri plugin in the app, a fake in tests).
pub trait ShortcutBackend: Send + 'static {
    /// Register a canonical accelerator. The backend delivers its events to the hotkey runtime.
    fn register(&mut self, accel: &str) -> Result<(), String>;
    /// Unregister a canonical accelerator.
    fn unregister(&mut self, accel: &str) -> Result<(), String>;
}

/// Registration bookkeeping (pure apart from the backend calls).
#[derive(Debug, Default)]
pub struct RegistrarState {
    permanent: BTreeSet<String>,
    temp: BTreeSet<String>,
    suspended: bool,
    actual: BTreeSet<String>,
}

impl RegistrarState {
    /// Create an empty state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Accelerators currently registered with the OS.
    pub fn actual(&self) -> &BTreeSet<String> {
        &self.actual
    }

    /// Replace the permanent set. Returns failures (`accel → OS error`) among the target set.
    pub fn set_permanent(&mut self, set: BTreeSet<String>, backend: &mut dyn ShortcutBackend) -> BTreeMap<String, String> {
        self.permanent = set;
        self.sync(backend)
    }

    /// Replace the temporary (chord) set.
    pub fn set_temp(&mut self, set: BTreeSet<String>, backend: &mut dyn ShortcutBackend) -> BTreeMap<String, String> {
        self.temp = set;
        self.sync(backend)
    }

    /// Suspend (unregister everything) or resume.
    pub fn set_suspended(&mut self, suspended: bool, backend: &mut dyn ShortcutBackend) -> BTreeMap<String, String> {
        self.suspended = suspended;
        if suspended {
            self.temp.clear();
        }
        self.sync(backend)
    }

    /// Check whether the OS accepts `accel` without keeping it registered.
    /// Accelerators already registered by us are accepted.
    pub fn probe(&mut self, accel: &str, backend: &mut dyn ShortcutBackend) -> Result<(), String> {
        if self.actual.contains(accel) {
            return Ok(());
        }
        backend.register(accel)?;
        if let Err(e) = backend.unregister(accel) {
            tracing::warn!("probe: could not unregister {accel}: {e}");
            self.actual.insert(accel.to_string());
        }
        Ok(())
    }

    /// Unregister everything (shutdown).
    pub fn clear(&mut self, backend: &mut dyn ShortcutBackend) {
        self.permanent.clear();
        self.temp.clear();
        self.sync(backend);
    }

    fn sync(&mut self, backend: &mut dyn ShortcutBackend) -> BTreeMap<String, String> {
        let target: BTreeSet<String> =
            if self.suspended { BTreeSet::new() } else { self.permanent.union(&self.temp).cloned().collect() };
        let stale: Vec<String> = self.actual.difference(&target).cloned().collect();
        for accel in stale {
            if let Err(e) = backend.unregister(&accel) {
                tracing::warn!("could not unregister shortcut {accel}: {e}");
            }
            self.actual.remove(&accel);
        }
        let mut failures = BTreeMap::new();
        let missing: Vec<String> = target.difference(&self.actual).cloned().collect();
        for accel in missing {
            match backend.register(&accel) {
                Ok(()) => {
                    self.actual.insert(accel);
                }
                Err(e) => {
                    failures.insert(accel, e);
                }
            }
        }
        failures
    }
}

enum RegOp {
    Permanent(BTreeSet<String>, Option<oneshot::Sender<BTreeMap<String, String>>>),
    Temp(BTreeSet<String>),
    Suspend(bool),
    Probe(String, oneshot::Sender<Result<(), String>>),
    Shutdown,
}

/// Handle to the registrar thread. Cheap to clone; all methods are non-blocking.
#[derive(Clone)]
pub struct Registrar {
    tx: mpsc::Sender<RegOp>,
}

impl Registrar {
    /// Start the registrar thread with `backend`.
    pub fn spawn(mut backend: Box<dyn ShortcutBackend>) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel::<RegOp>();
        thread::Builder::new().name("sounder-hotkey-registrar".into()).spawn(move || {
            let mut state = RegistrarState::new();
            while let Ok(op) = rx.recv() {
                match op {
                    RegOp::Permanent(set, reply) => {
                        let failures = state.set_permanent(set, backend.as_mut());
                        if let Some(reply) = reply {
                            let _ = reply.send(failures);
                        }
                    }
                    RegOp::Temp(set) => {
                        let failures = state.set_temp(set, backend.as_mut());
                        for (accel, e) in failures {
                            tracing::debug!("chord key {accel} unavailable: {e}");
                        }
                    }
                    RegOp::Suspend(s) => {
                        let failures = state.set_suspended(s, backend.as_mut());
                        for (accel, e) in failures {
                            tracing::warn!("could not re-register {accel}: {e}");
                        }
                    }
                    RegOp::Probe(accel, reply) => {
                        let _ = reply.send(state.probe(&accel, backend.as_mut()));
                    }
                    RegOp::Shutdown => {
                        state.clear(backend.as_mut());
                        break;
                    }
                }
            }
        })?;
        Ok(Self { tx })
    }

    /// Replace the permanent set; the returned receiver yields registration failures.
    pub fn set_permanent(&self, set: BTreeSet<String>) -> oneshot::Receiver<BTreeMap<String, String>> {
        let (reply, rx) = oneshot::channel();
        if self.tx.send(RegOp::Permanent(set, Some(reply))).is_err() {
            tracing::warn!("hotkey registrar is not running");
        }
        rx
    }

    /// Replace the temporary chord set.
    pub fn set_temp(&self, set: BTreeSet<String>) {
        let _ = self.tx.send(RegOp::Temp(set));
    }

    /// Suspend or resume all registrations.
    pub fn set_suspended(&self, suspended: bool) {
        let _ = self.tx.send(RegOp::Suspend(suspended));
    }

    /// Ask whether the OS accepts `accel`.
    pub async fn probe(&self, accel: &str) -> Result<(), String> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(RegOp::Probe(accel.to_string(), reply))
            .map_err(|_| "hotkey registrar is not running".to_string())?;
        rx.await.map_err(|_| "hotkey registrar stopped".to_string())?
    }

    /// Unregister everything and stop the thread.
    pub fn shutdown(&self) {
        let _ = self.tx.send(RegOp::Shutdown);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use parking_lot::Mutex;
    use std::sync::Arc;

    /// Fake OS: records calls; refuses accelerators listed in `taken`.
    #[derive(Clone, Default)]
    pub(crate) struct FakeBackend {
        pub calls: Arc<Mutex<Vec<String>>>,
        pub taken: Arc<Mutex<BTreeSet<String>>>,
        pub registered: Arc<Mutex<BTreeSet<String>>>,
    }

    impl ShortcutBackend for FakeBackend {
        fn register(&mut self, accel: &str) -> Result<(), String> {
            self.calls.lock().push(format!("+{accel}"));
            if self.taken.lock().contains(accel) {
                return Err("already registered by another application".into());
            }
            if !self.registered.lock().insert(accel.to_string()) {
                return Err("already registered".into());
            }
            Ok(())
        }
        fn unregister(&mut self, accel: &str) -> Result<(), String> {
            self.calls.lock().push(format!("-{accel}"));
            self.registered.lock().remove(accel);
            Ok(())
        }
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn diff_registration() {
        let mut b = FakeBackend::default();
        let mut s = RegistrarState::new();
        assert!(s.set_permanent(set(&["F1", "F2"]), &mut b).is_empty());
        assert!(s.set_permanent(set(&["F2", "F3"]), &mut b).is_empty());
        assert_eq!(*b.calls.lock(), vec!["+F1", "+F2", "-F1", "+F3"]);
        assert_eq!(s.actual(), &set(&["F2", "F3"]));
    }

    #[test]
    fn failures_are_reported_and_retried() {
        let mut b = FakeBackend::default();
        b.taken.lock().insert("F5".into());
        let mut s = RegistrarState::new();
        let f = s.set_permanent(set(&["F5", "F6"]), &mut b);
        assert_eq!(f.keys().cloned().collect::<Vec<_>>(), vec!["F5".to_string()]);
        b.taken.lock().clear();
        let f = s.set_permanent(set(&["F5", "F6"]), &mut b);
        assert!(f.is_empty());
        assert_eq!(s.actual(), &set(&["F5", "F6"]));
    }

    #[test]
    fn temp_keys_union_and_overlap() {
        let mut b = FakeBackend::default();
        let mut s = RegistrarState::new();
        s.set_permanent(set(&["Control+K", "1"]), &mut b);
        s.set_temp(set(&["1", "2"]), &mut b);
        assert_eq!(s.actual(), &set(&["1", "2", "Control+K"]));
        s.set_temp(BTreeSet::new(), &mut b);
        // "1" stays: it is also permanent.
        assert_eq!(s.actual(), &set(&["1", "Control+K"]));
    }

    #[test]
    fn suspend_and_resume() {
        let mut b = FakeBackend::default();
        let mut s = RegistrarState::new();
        s.set_permanent(set(&["F1"]), &mut b);
        s.set_temp(set(&["2"]), &mut b);
        s.set_suspended(true, &mut b);
        assert!(s.actual().is_empty());
        assert!(b.registered.lock().is_empty());
        // Permanent changes while suspended are remembered but not applied.
        s.set_permanent(set(&["F1", "F2"]), &mut b);
        assert!(s.actual().is_empty());
        s.set_suspended(false, &mut b);
        assert_eq!(s.actual(), &set(&["F1", "F2"]));
    }

    #[test]
    fn probe_semantics() {
        let mut b = FakeBackend::default();
        b.taken.lock().insert("F9".into());
        let mut s = RegistrarState::new();
        s.set_permanent(set(&["F1"]), &mut b);
        assert!(s.probe("F1", &mut b).is_ok());
        assert!(s.probe("F2", &mut b).is_ok());
        assert!(!b.registered.lock().contains("F2"));
        assert!(s.probe("F9", &mut b).is_err());
    }

    #[test]
    fn clear_unregisters_all() {
        let mut b = FakeBackend::default();
        let mut s = RegistrarState::new();
        s.set_permanent(set(&["F1", "F2"]), &mut b);
        s.clear(&mut b);
        assert!(s.actual().is_empty());
        assert!(b.registered.lock().is_empty());
    }

    #[tokio::test]
    async fn threaded_registrar_orders_requests() {
        let b = FakeBackend::default();
        let calls = b.calls.clone();
        let r = Registrar::spawn(Box::new(b.clone())).unwrap_or_else(|e| panic!("spawn: {e}"));
        r.set_temp(set(&["2"]));
        let failures = r.set_permanent(set(&["F1"])).await.unwrap_or_default();
        assert!(failures.is_empty());
        assert!(r.probe("F3").await.is_ok());
        r.set_suspended(true);
        assert!(r.probe("F1").await.is_ok());
        assert!(b.registered.lock().is_empty());
        r.shutdown();
        let log = calls.lock().clone();
        assert_eq!(&log[..2], &["+2".to_string(), "+F1".to_string()]);
    }
}
