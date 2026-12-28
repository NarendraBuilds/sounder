//! Delivery of [`DeckBackend::device_status`] calls.
//!
//! Sessions must never block on the app, so status changes are queued and a single task forwards
//! them in order, batching whatever is pending into one `spawn_blocking` call.

use std::sync::Arc;

use sounder_model::DeviceId;
use tokio::sync::mpsc;

use crate::DeckBackend;

/// Most events forwarded per blocking call.
const MAX_BATCH: usize = 64;

#[derive(Debug)]
struct StatusEvent {
    device_id: DeviceId,
    connected: bool,
    rtt_ms: Option<u32>,
}

/// Queues `device_status` notifications for the app, preserving their order.
#[derive(Debug, Clone)]
pub(crate) struct StatusReporter {
    tx: mpsc::UnboundedSender<StatusEvent>,
}

impl StatusReporter {
    /// Spawn the forwarding task on the current tokio runtime. It stops once every reporter clone
    /// has been dropped and the queue is drained.
    pub(crate) fn spawn(backend: Arc<dyn DeckBackend>) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(forward(backend, rx));
        Self { tx }
    }

    /// The device's first connection was authenticated.
    pub(crate) fn connected(&self, device_id: &str) {
        self.push(device_id, true, None);
    }

    /// The device's last connection went away; `rtt_ms` is the last measurement, if any.
    pub(crate) fn disconnected(&self, device_id: &str, rtt_ms: Option<u32>) {
        self.push(device_id, false, rtt_ms);
    }

    /// A new round-trip measurement for a connected device.
    pub(crate) fn rtt(&self, device_id: &str, rtt_ms: u32) {
        self.push(device_id, true, Some(rtt_ms));
    }

    fn push(&self, device_id: &str, connected: bool, rtt_ms: Option<u32>) {
        let event = StatusEvent { device_id: device_id.to_owned(), connected, rtt_ms };
        if self.tx.send(event).is_err() {
            tracing::debug!(device = device_id, "status task gone; dropping device status");
        }
    }
}

async fn forward(backend: Arc<dyn DeckBackend>, mut rx: mpsc::UnboundedReceiver<StatusEvent>) {
    let mut batch = Vec::with_capacity(MAX_BATCH);
    while rx.recv_many(&mut batch, MAX_BATCH).await > 0 {
        let events = std::mem::replace(&mut batch, Vec::with_capacity(MAX_BATCH));
        let backend = backend.clone();
        let delivered = tokio::task::spawn_blocking(move || {
            for e in events {
                let call = || backend.device_status(&e.device_id, e.connected, e.rtt_ms);
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)).is_err() {
                    tracing::error!(device = %e.device_id, "DeckBackend::device_status panicked");
                }
            }
        })
        .await;
        if let Err(e) = delivered {
            tracing::error!(error = %e, "device status task failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use parking_lot::Mutex;
    use sounder_model::deck::{ClientMsg, DeckState, ServerMsg};

    use super::*;

    #[derive(Default)]
    struct Recorder {
        calls: Mutex<Vec<(String, bool, Option<u32>)>>,
    }

    impl DeckBackend for Recorder {
        fn verify_device(&self, _: &str, _: &str) -> bool {
            false
        }
        fn register_device(&self, _: &str, _: &str) -> Result<(DeviceId, String), String> {
            Err("unused".into())
        }
        fn device_status(&self, device_id: &str, connected: bool, rtt_ms: Option<u32>) {
            if device_id == "d_panic" {
                panic!("backend bug");
            }
            self.calls.lock().push((device_id.to_owned(), connected, rtt_ms));
        }
        fn snapshot(&self) -> ServerMsg {
            ServerMsg::Revoked
        }
        fn state(&self) -> DeckState {
            DeckState {
                fx_enabled: false,
                preset_id: String::new(),
                mic_muted: false,
                gate_open: false,
                soundboard_db: 0.0,
                voice_db: 0.0,
                monitor_db: 0.0,
                active_profile_id: None,
                active_profile_name: None,
            }
        }
        fn handle(&self, _: &str, _: ClientMsg) -> Option<ServerMsg> {
            None
        }
    }

    #[tokio::test]
    async fn events_arrive_in_order_and_survive_backend_panics() {
        let backend = Arc::new(Recorder::default());
        let reporter = StatusReporter::spawn(backend.clone());
        reporter.connected("d_a");
        reporter.rtt("d_a", 12);
        reporter.disconnected("d_panic", None);
        reporter.disconnected("d_a", Some(12));
        reporter.connected("d_b");
        for _ in 0..300 {
            if backend.calls.lock().len() >= 4 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let calls = backend.calls.lock().clone();
        let expected = [
            ("d_a".to_owned(), true, None),
            ("d_a".to_owned(), true, Some(12)),
            ("d_a".to_owned(), false, Some(12)),
            ("d_b".to_owned(), true, None),
        ];
        assert_eq!(calls, expected);
    }
}
