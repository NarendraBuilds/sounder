//! OS services used by the app core, behind a trait so the core can be tested without them.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// Callback for mouse side-button events: `(accelerator name, pressed)`.
pub type MouseCallback = Box<dyn Fn(&'static str, bool) + Send + Sync + 'static>;

/// Stops a mouse capture when dropped.
pub struct MouseCapture {
    stop: Option<mpsc::Sender<()>>,
}

impl MouseCapture {
    /// A capture that does nothing (tests, unsupported platforms).
    pub fn inert() -> Self {
        Self { stop: None }
    }

    /// Wrap a stop channel: dropping the capture sends on (or closes) it.
    pub fn from_stop(stop: mpsc::Sender<()>) -> Self {
        Self { stop: Some(stop) }
    }
}

impl Drop for MouseCapture {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

/// OS integration needed by the core.
pub trait Platform: Send + Sync + 'static {
    /// Press or release a key (auto-press game PTT).
    fn send_key(&self, key: &str, down: bool) -> Result<(), String>;
    /// File name of the foreground process, when detectable.
    fn foreground_process(&self) -> Option<String>;
    /// Open the OS sound settings.
    fn open_sound_settings(&self) -> Result<(), String>;
    /// Computer name (default deck server name).
    fn computer_name(&self) -> String;
    /// LAN IPv4 addresses (shown when the deck server is not running).
    fn lan_addresses(&self) -> Vec<String>;
    /// Start observing mouse side buttons.
    fn start_mouse_capture(&self, callback: MouseCallback) -> Result<MouseCapture, String>;
}

/// The real implementation, backed by `sounder-platform`.
#[derive(Debug, Default, Clone, Copy)]
pub struct NativePlatform;

impl Platform for NativePlatform {
    fn send_key(&self, key: &str, down: bool) -> Result<(), String> {
        sounder_platform::keys::send_key(key, down).map_err(|e| e.to_string())
    }

    fn foreground_process(&self) -> Option<String> {
        sounder_platform::foreground_process_name()
    }

    fn open_sound_settings(&self) -> Result<(), String> {
        sounder_platform::open_sound_settings().map_err(|e| e.to_string())
    }

    fn computer_name(&self) -> String {
        sounder_platform::computer_name()
    }

    fn lan_addresses(&self) -> Vec<String> {
        sounder_platform::lan_ipv4_addresses().into_iter().map(|a| a.to_string()).collect()
    }

    /// The hook handle lives on its own thread (it may not be `Send` on every platform); dropping
    /// the returned capture ends that thread, which drops (uninstalls) the hook.
    fn start_mouse_capture(&self, callback: MouseCallback) -> Result<MouseCapture, String> {
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        thread::Builder::new()
            .name("sounder-mouse-hook".into())
            .spawn(move || {
                let hook = sounder_platform::start_mouse_hook(Box::new(move |ev| callback(ev.button.name(), ev.pressed)));
                match hook {
                    // `_hook` is a real binding: it lives until the stop signal, then this arm
                    // ends and drops (uninstalls) it.
                    Ok(_hook) => {
                        let _ = ready_tx.send(Ok(()));
                        let _ = stop_rx.recv();
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e.to_string()));
                    }
                }
            })
            .map_err(|e| format!("could not start the mouse hook thread: {e}"))?;
        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(())) => Ok(MouseCapture::from_stop(stop_tx)),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the mouse hook did not start in time".into()),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use parking_lot::Mutex;
    use std::sync::Arc;

    /// Scriptable platform for core tests.
    #[derive(Default)]
    pub(crate) struct FakePlatform {
        pub keys: Mutex<Vec<(String, bool)>>,
        pub foreground: Mutex<Option<String>>,
        pub mouse_ok: bool,
        pub mouse_callback: Arc<Mutex<Option<MouseCallback>>>,
        pub mouse_starts: Mutex<u32>,
    }

    impl Platform for FakePlatform {
        fn send_key(&self, key: &str, down: bool) -> Result<(), String> {
            self.keys.lock().push((key.to_string(), down));
            Ok(())
        }
        fn foreground_process(&self) -> Option<String> {
            self.foreground.lock().clone()
        }
        fn open_sound_settings(&self) -> Result<(), String> {
            Err("not supported on this platform".into())
        }
        fn computer_name(&self) -> String {
            "Test PC".into()
        }
        fn lan_addresses(&self) -> Vec<String> {
            vec!["192.168.1.20".into()]
        }
        fn start_mouse_capture(&self, callback: MouseCallback) -> Result<MouseCapture, String> {
            *self.mouse_starts.lock() += 1;
            if self.mouse_ok {
                *self.mouse_callback.lock() = Some(callback);
                Ok(MouseCapture::inert())
            } else {
                Err("not supported on this platform".into())
            }
        }
    }

    #[test]
    fn capture_drop_signals_stop() {
        let (tx, rx) = mpsc::channel();
        drop(MouseCapture::from_stop(tx));
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_ok());
        drop(MouseCapture::inert());
    }

    #[test]
    fn native_platform_degrades_gracefully() {
        let p = NativePlatform;
        assert!(!p.computer_name().is_empty());
        let _ = p.foreground_process();
        let _ = p.lan_addresses();
    }
}
