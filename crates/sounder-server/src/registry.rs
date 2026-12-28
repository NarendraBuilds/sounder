//! Connection registry: every live WebSocket connection, its bounded outbound queue and close
//! signal, and per-device connection counts.
//!
//! Sending never blocks: frames are pushed with `try_send`; a full queue means the client is too
//! slow and the connection is closed with 1008 instead of stalling the caller.
//!
//! Authentication takes two steps so a new session misses nothing. [`Conn::begin_auth`] makes the
//! connection buffer broadcasts while its snapshot is built. [`Registry::authenticate`] then
//! queues the session's first frames, then the buffered broadcasts, and only then makes it live.
//! Revoked devices are remembered, so a `hello` verified just before a revocation cannot
//! authenticate after it.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::extract::ws::Utf8Bytes;
use parking_lot::{Mutex, RwLock};
use sounder_model::DeviceId;
use tokio::sync::{Notify, mpsc};

/// Capacity of each connection's outbound queue (PROTOCOL.md §5).
pub(crate) const OUTBOUND_QUEUE: usize = 256;
/// Hard cap on simultaneous connections (authenticated or not).
pub(crate) const MAX_CONNECTIONS: usize = 64;

/// WebSocket close code for policy violations (queue overflow).
pub(crate) const CLOSE_POLICY: u16 = 1008;
/// WebSocket close code for a normal closure (idle timeout, kicked device).
pub(crate) const CLOSE_NORMAL: u16 = 1000;
/// WebSocket close code for "try again later" (too many connections).
pub(crate) const CLOSE_TRY_AGAIN: u16 = 1013;
/// WebSocket close code for an unexpected server error.
pub(crate) const CLOSE_INTERNAL: u16 = 1011;

const NO_RTT: u32 = u32::MAX;

/// A frame waiting in a connection's outbound queue.
#[derive(Debug)]
pub(crate) enum Outbound {
    /// A JSON text frame.
    Text(Utf8Bytes),
    /// Send a close frame and stop writing.
    Close(u16, &'static str),
}

/// One live WebSocket connection, shared between its session task and the registry.
#[derive(Debug)]
pub(crate) struct Conn {
    id: u64,
    tx: mpsc::Sender<Outbound>,
    device_id: OnceLock<DeviceId>,
    closing: AtomicBool,
    /// Set once the connection no longer counts towards its device's live connections.
    released: AtomicBool,
    close_code: AtomicU16,
    /// Wakes the writer: send `close_code` now, skipping queued frames.
    kill_writer: Notify,
    /// Wakes the reader: a close was initiated; wind the connection down.
    closing_notify: Notify,
    rtt_ms: AtomicU32,
    epoch: Instant,
    /// Broadcasts held back while the connection authenticates. `Some` between
    /// [`Conn::begin_auth`] and [`Registry::authenticate`].
    pending: Mutex<Option<Vec<Utf8Bytes>>>,
}

impl Conn {
    /// Registry-unique connection id.
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    /// The authenticated device, if `hello`/`pair` succeeded.
    pub(crate) fn device_id(&self) -> Option<&DeviceId> {
        self.device_id.get()
    }

    /// Authenticated and not being closed: may receive broadcasts and issue commands.
    pub(crate) fn is_active(&self) -> bool {
        self.device_id.get().is_some() && !self.is_closing()
    }

    /// A close has been initiated.
    pub(crate) fn is_closing(&self) -> bool {
        self.closing.load(Ordering::Acquire)
    }

    /// The close code chosen when the close was initiated (0 if none yet).
    pub(crate) fn close_code(&self) -> u16 {
        self.close_code.load(Ordering::Acquire)
    }

    /// Microseconds since the connection was created (monotonic; used for ping payloads).
    pub(crate) fn elapsed_micros(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_micros()).unwrap_or(u64::MAX)
    }

    /// Last measured round-trip time.
    pub(crate) fn rtt_ms(&self) -> Option<u32> {
        match self.rtt_ms.load(Ordering::Relaxed) {
            NO_RTT => None,
            v => Some(v),
        }
    }

    /// Record a round-trip measurement.
    pub(crate) fn set_rtt_ms(&self, rtt: u32) {
        self.rtt_ms.store(rtt.min(NO_RTT - 1), Ordering::Relaxed);
    }

    /// Queue a text frame. A full queue closes the connection with 1008. Returns whether queued.
    pub(crate) fn send_text(&self, text: Utf8Bytes) -> bool {
        if self.is_closing() {
            return false;
        }
        match self.tx.try_send(Outbound::Text(text)) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(_)) => {
                tracing::warn!(conn = self.id, device = ?self.device_id(), "outbound queue full; closing slow client");
                self.kill(CLOSE_POLICY);
                false
            }
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
    }

    /// Queue `frames` followed by a close frame with `code`. Frames already queued are sent first.
    /// If the queue cannot take them, the connection is closed with `code` right away.
    pub(crate) fn close_after(&self, frames: &[Utf8Bytes], code: u16, reason: &'static str) {
        if !self.begin_close(code) {
            return;
        }
        let queued = frames.iter().all(|f| self.tx.try_send(Outbound::Text(f.clone())).is_ok())
            && self.tx.try_send(Outbound::Close(code, reason)).is_ok();
        if !queued {
            self.kill_writer.notify_one();
        }
        self.closing_notify.notify_one();
    }

    /// Close immediately with `code`, dropping whatever is still queued.
    pub(crate) fn kill(&self, code: u16) {
        if self.begin_close(code) {
            self.kill_writer.notify_one();
            self.closing_notify.notify_one();
        }
    }

    /// Start buffering broadcasts. Call it before reading the snapshot the connection will be
    /// sent, so that changes made while the snapshot is built still reach it.
    pub(crate) fn begin_auth(&self) {
        self.pending.lock().get_or_insert_with(Vec::new);
    }

    /// Hold `text` back until the connection is authenticated, if it is authenticating. A buffer
    /// that grows past [`OUTBOUND_QUEUE`] could not be queued anyway, so close with 1008.
    fn buffer(&self, text: &Utf8Bytes) {
        let mut pending = self.pending.lock();
        let Some(frames) = pending.as_mut() else { return };
        if frames.len() < OUTBOUND_QUEUE {
            frames.push(text.clone());
            return;
        }
        *pending = None;
        drop(pending);
        tracing::warn!(conn = self.id, "too many broadcasts while authenticating; closing");
        self.kill(CLOSE_POLICY);
    }

    /// Mark the connection as closing with `code`; false if a close was already initiated.
    fn begin_close(&self, code: u16) -> bool {
        if self.closing.swap(true, Ordering::AcqRel) {
            return false;
        }
        self.close_code.store(code, Ordering::Release);
        true
    }

    /// Resolves when the writer must send the close frame immediately.
    pub(crate) async fn killed(&self) {
        self.kill_writer.notified().await;
    }

    /// Resolves once a close has been initiated by anyone.
    pub(crate) async fn closing(&self) {
        self.closing_notify.notified().await;
    }
}

#[derive(Debug, Default)]
struct Inner {
    conns: HashMap<u64, std::sync::Arc<Conn>>,
    /// Number of authenticated connections per device.
    devices: HashMap<DeviceId, usize>,
    /// Devices revoked while the server runs. They can never authenticate again. Device ids are
    /// not reused, so the set only grows by one per revocation.
    revoked: HashSet<DeviceId>,
    stopped: bool,
}

/// Why [`Registry::authenticate`] refused a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuthRefused {
    /// The device was revoked: close with 4403.
    Revoked,
    /// The connection is closing, unregistered or already authenticated.
    Closed,
}

/// Why a connection could not be registered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InsertError {
    /// The server is shutting down.
    Stopped,
    /// [`MAX_CONNECTIONS`] reached.
    Full,
}

/// All live connections.
#[derive(Debug, Default)]
pub(crate) struct Registry {
    inner: RwLock<Inner>,
    next_id: AtomicU64,
    emptied: Notify,
}

impl Registry {
    /// Register a new (unauthenticated) connection and return it with its outbound queue.
    pub(crate) fn insert(&self) -> Result<(std::sync::Arc<Conn>, mpsc::Receiver<Outbound>), InsertError> {
        let mut inner = self.inner.write();
        if inner.stopped {
            return Err(InsertError::Stopped);
        }
        if inner.conns.len() >= MAX_CONNECTIONS {
            return Err(InsertError::Full);
        }
        let (tx, rx) = mpsc::channel(OUTBOUND_QUEUE);
        let conn = std::sync::Arc::new(Conn {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            tx,
            device_id: OnceLock::new(),
            closing: AtomicBool::new(false),
            released: AtomicBool::new(false),
            close_code: AtomicU16::new(0),
            kill_writer: Notify::new(),
            closing_notify: Notify::new(),
            rtt_ms: AtomicU32::new(NO_RTT),
            epoch: Instant::now(),
            pending: Mutex::new(None),
        });
        inner.conns.insert(conn.id, conn.clone());
        Ok((conn, rx))
    }

    /// Mark `conn` as authenticated as `device_id`. Queues `frames` (welcome, snapshot, state),
    /// then the broadcasts buffered since [`Conn::begin_auth`]. This all happens under the
    /// registry lock, so no broadcast can overtake them or slip in between. Returns whether this
    /// is the device's first live connection.
    pub(crate) fn authenticate(&self, conn: &Conn, device_id: &str, frames: &[Utf8Bytes]) -> Result<bool, AuthRefused> {
        let mut inner = self.inner.write();
        let buffered = conn.pending.lock().take().unwrap_or_default();
        if inner.revoked.contains(device_id) {
            return Err(AuthRefused::Revoked);
        }
        if conn.is_closing() || !inner.conns.contains_key(&conn.id) || conn.device_id().is_some() {
            return Err(AuthRefused::Closed);
        }
        for frame in frames.iter().chain(&buffered) {
            conn.send_text(frame.clone());
        }
        if conn.is_closing() || conn.device_id.set(device_id.to_owned()).is_err() {
            return Err(AuthRefused::Closed);
        }
        let count = inner.devices.entry(device_id.to_owned()).or_insert(0);
        *count += 1;
        Ok(*count == 1)
    }

    /// Forget a finished connection. Returns the device id if this was its last live connection.
    pub(crate) fn remove(&self, conn: &Conn) -> Option<DeviceId> {
        let mut inner = self.inner.write();
        let removed = inner.conns.remove(&conn.id).is_some();
        let last = if removed { Self::release_locked(&mut inner, conn) } else { None };
        if inner.conns.is_empty() {
            self.emptied.notify_waiters();
        }
        last
    }

    /// Stop counting `conn` as a live connection of its device (idempotent). Returns the device id
    /// if this was its last live connection. Called as soon as a connection starts winding down so
    /// the app learns about the disconnect without waiting for the close handshake.
    pub(crate) fn release_device(&self, conn: &Conn) -> Option<DeviceId> {
        let mut inner = self.inner.write();
        Self::release_locked(&mut inner, conn)
    }

    fn release_locked(inner: &mut Inner, conn: &Conn) -> Option<DeviceId> {
        let device = conn.device_id()?;
        if conn.released.swap(true, Ordering::AcqRel) {
            return None;
        }
        let count = inner.devices.get_mut(device)?;
        *count = count.saturating_sub(1);
        if *count > 0 {
            return None;
        }
        inner.devices.remove(device);
        Some(device.clone())
    }

    /// Queue `text` on every active (authenticated, not closing) connection, and hold it back for
    /// connections that are authenticating.
    pub(crate) fn broadcast(&self, text: &Utf8Bytes) {
        let inner = self.inner.read();
        for conn in inner.conns.values() {
            if conn.is_active() {
                conn.send_text(text.clone());
            } else if !conn.is_closing() {
                conn.buffer(text);
            }
        }
    }

    /// Queue `text` on every active connection of `device_id`.
    pub(crate) fn send_to(&self, device_id: &str, text: &Utf8Bytes) {
        let inner = self.inner.read();
        for conn in inner.conns.values().filter(|c| c.is_active() && c.device_id().is_some_and(|d| d == device_id)) {
            conn.send_text(text.clone());
        }
    }

    /// Close every connection of `device_id`, sending `frames` first.
    pub(crate) fn close_device(&self, device_id: &str, frames: &[Utf8Bytes], code: u16, reason: &'static str) -> usize {
        Self::close_locked(&self.inner.read(), device_id, frames, code, reason)
    }

    /// Revoke `device_id`. Closes its connections with `frames` and `code`, and refuses it in every
    /// later [`Registry::authenticate`], including sessions whose `hello` is being verified now.
    pub(crate) fn revoke(&self, device_id: &str, frames: &[Utf8Bytes], code: u16, reason: &'static str) -> usize {
        let mut inner = self.inner.write();
        inner.revoked.insert(device_id.to_owned());
        Self::close_locked(&inner, device_id, frames, code, reason)
    }

    fn close_locked(inner: &Inner, device_id: &str, frames: &[Utf8Bytes], code: u16, reason: &'static str) -> usize {
        let mut closed = 0;
        for conn in inner.conns.values().filter(|c| c.device_id().is_some_and(|d| d == device_id)) {
            conn.close_after(frames, code, reason);
            closed += 1;
        }
        closed
    }

    /// Refuse new connections and close all existing ones with `code`.
    pub(crate) fn stop(&self, code: u16) {
        let mut inner = self.inner.write();
        inner.stopped = true;
        for conn in inner.conns.values() {
            conn.kill(code);
        }
    }

    /// Number of registered connections.
    pub(crate) fn len(&self) -> usize {
        self.inner.read().conns.len()
    }

    /// Active devices (deduplicated) with their most recent RTT.
    pub(crate) fn connected_devices(&self) -> Vec<(DeviceId, Option<u32>)> {
        let inner = self.inner.read();
        let mut out: Vec<(DeviceId, Option<u32>)> = Vec::new();
        for conn in inner.conns.values().filter(|c| c.is_active()) {
            let Some(device) = conn.device_id() else { continue };
            match out.iter_mut().find(|(d, _)| d == device) {
                Some((_, rtt)) => *rtt = rtt.or(conn.rtt_ms()),
                None => out.push((device.clone(), conn.rtt_ms())),
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Wait until no connection is registered, at most `timeout`. Returns whether it emptied.
    pub(crate) async fn wait_empty(&self, timeout: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.emptied.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.len() == 0 {
                return true;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self.len() == 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Utf8Bytes {
        Utf8Bytes::from(s)
    }

    fn drain(rx: &mut mpsc::Receiver<Outbound>) -> Vec<String> {
        let mut out = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            out.push(match msg {
                Outbound::Text(t) => t.as_str().to_owned(),
                Outbound::Close(code, _) => format!("close:{code}"),
            });
        }
        out
    }

    #[test]
    fn broadcast_only_reaches_authenticated() {
        let reg = Registry::default();
        let (a, mut rx_a) = reg.insert().expect("a");
        let (_b, mut rx_b) = reg.insert().expect("b");
        assert_eq!(reg.authenticate(&a, "d_a", &[text("snap"), text("state")]), Ok(true));
        reg.broadcast(&text("hi"));
        assert_eq!(drain(&mut rx_a), ["snap", "state", "hi"]);
        assert!(drain(&mut rx_b).is_empty());
    }

    #[test]
    fn send_to_targets_device() {
        let reg = Registry::default();
        let (a, mut rx_a) = reg.insert().expect("a");
        let (b, mut rx_b) = reg.insert().expect("b");
        reg.authenticate(&a, "d_a", &[]).expect("auth a");
        reg.authenticate(&b, "d_b", &[]).expect("auth b");
        reg.send_to("d_b", &text("x"));
        assert!(drain(&mut rx_a).is_empty());
        assert_eq!(drain(&mut rx_b), ["x"]);
    }

    #[test]
    fn overflow_kills_with_1008() {
        let reg = Registry::default();
        let (a, _rx) = reg.insert().expect("a");
        reg.authenticate(&a, "d_a", &[]).expect("auth a");
        for _ in 0..OUTBOUND_QUEUE {
            assert!(a.send_text(text("x")));
        }
        assert!(!a.is_closing());
        assert!(!a.send_text(text("overflow")));
        assert!(a.is_closing());
        assert_eq!(a.close_code(), CLOSE_POLICY);
        // Closing connections no longer receive broadcasts.
        assert!(!a.send_text(text("more")));
    }

    #[test]
    fn device_counts_track_first_and_last() {
        let reg = Registry::default();
        let (a, _ra) = reg.insert().expect("a");
        let (b, _rb) = reg.insert().expect("b");
        assert_eq!(reg.authenticate(&a, "d_x", &[]), Ok(true));
        assert_eq!(reg.authenticate(&b, "d_x", &[]), Ok(false));
        assert_eq!(reg.authenticate(&b, "d_x", &[]), Err(AuthRefused::Closed), "already authenticated");
        assert_eq!(reg.connected_devices().len(), 1);
        assert_eq!(reg.remove(&a), None);
        assert_eq!(reg.remove(&b), Some("d_x".to_owned()));
        assert_eq!(reg.len(), 0);
    }

    #[test]
    fn closing_connection_is_not_authenticated() {
        let reg = Registry::default();
        let (a, _ra) = reg.insert().expect("a");
        a.kill(1001);
        assert_eq!(reg.authenticate(&a, "d_x", &[]), Err(AuthRefused::Closed));
        assert!(reg.connected_devices().is_empty());
        assert_eq!(reg.remove(&a), None);
    }

    #[test]
    fn release_is_idempotent() {
        let reg = Registry::default();
        let (a, _ra) = reg.insert().expect("a");
        let (u, _ru) = reg.insert().expect("unauthenticated");
        reg.authenticate(&a, "d_x", &[]).expect("auth");
        assert_eq!(reg.release_device(&a), Some("d_x".to_owned()));
        assert_eq!(reg.release_device(&a), None);
        assert_eq!(reg.remove(&a), None);
        assert_eq!(reg.release_device(&u), None);
        assert_eq!(reg.remove(&u), None);
        assert_eq!(reg.len(), 0);
    }

    #[test]
    fn close_device_queues_frames_then_close() {
        let reg = Registry::default();
        let (a, mut rx) = reg.insert().expect("a");
        reg.authenticate(&a, "d_a", &[]).expect("auth a");
        assert_eq!(reg.close_device("d_a", &[text("revoked")], 4403, "revoked"), 1);
        assert!(a.is_closing());
        assert_eq!(drain(&mut rx), ["revoked", "close:4403"]);
        assert_eq!(reg.close_device("d_unknown", &[], 4403, "revoked"), 0);
    }

    #[test]
    fn broadcasts_during_auth_follow_the_first_frames() {
        let reg = Registry::default();
        let (a, mut rx) = reg.insert().expect("a");
        let (idle, mut rx_idle) = reg.insert().expect("not authenticating");
        a.begin_auth();
        reg.broadcast(&text("delta"));
        reg.broadcast(&text("playback"));
        assert!(drain(&mut rx).is_empty(), "held back until authenticated");
        assert_eq!(reg.authenticate(&a, "d_a", &[text("welcome"), text("snap"), text("state")]), Ok(true));
        reg.broadcast(&text("later"));
        assert_eq!(drain(&mut rx), ["welcome", "snap", "state", "delta", "playback", "later"]);
        // A connection that has not started authenticating keeps ignoring broadcasts.
        assert!(drain(&mut rx_idle).is_empty());
        assert_eq!(reg.authenticate(&idle, "d_b", &[]), Ok(true));
        assert!(drain(&mut rx_idle).is_empty(), "nothing was buffered for it");
    }

    #[test]
    fn too_many_broadcasts_during_auth_close_with_1008() {
        let reg = Registry::default();
        let (a, _rx) = reg.insert().expect("a");
        a.begin_auth();
        for _ in 0..=OUTBOUND_QUEUE {
            reg.broadcast(&text("x"));
        }
        assert!(a.is_closing());
        assert_eq!(a.close_code(), CLOSE_POLICY);
        assert_eq!(reg.authenticate(&a, "d_a", &[]), Err(AuthRefused::Closed));
    }

    #[test]
    fn revoked_device_cannot_authenticate() {
        let reg = Registry::default();
        let (live, mut rx_live) = reg.insert().expect("live");
        reg.authenticate(&live, "d_a", &[]).expect("auth");
        // A second session verified its token before the revocation and authenticates after it.
        let (late, mut rx_late) = reg.insert().expect("late");
        late.begin_auth();
        assert_eq!(reg.revoke("d_a", &[text("revoked")], 4403, "revoked"), 1);
        assert_eq!(drain(&mut rx_live), ["revoked", "close:4403"]);
        assert_eq!(reg.authenticate(&late, "d_a", &[text("welcome"), text("snap")]), Err(AuthRefused::Revoked));
        assert!(drain(&mut rx_late).is_empty(), "no welcome or snapshot for a revoked device");
        assert!(late.device_id().is_none());
        assert!(reg.connected_devices().is_empty());
        // Other devices are unaffected.
        let (other, _rx) = reg.insert().expect("other");
        assert_eq!(reg.authenticate(&other, "d_b", &[]), Ok(true));
    }

    #[test]
    fn stop_refuses_new_connections() {
        let reg = Registry::default();
        let (a, _ra) = reg.insert().expect("a");
        reg.stop(1001);
        assert!(a.is_closing());
        assert_eq!(a.close_code(), 1001);
        assert_eq!(reg.insert().err(), Some(InsertError::Stopped));
    }

    #[test]
    fn connection_cap() {
        let reg = Registry::default();
        let held: Vec<_> = (0..MAX_CONNECTIONS).map(|_| reg.insert().expect("conn")).collect();
        assert_eq!(reg.insert().err(), Some(InsertError::Full));
        drop(held);
    }

    #[test]
    fn first_close_code_wins() {
        let reg = Registry::default();
        let (a, _ra) = reg.insert().expect("a");
        a.kill(4403);
        a.kill(1001);
        assert_eq!(a.close_code(), 4403);
    }

    #[tokio::test]
    async fn wait_empty_resolves_on_last_removal() {
        let reg = std::sync::Arc::new(Registry::default());
        let (a, _ra) = reg.insert().expect("a");
        let reg2 = reg.clone();
        let waiter = tokio::spawn(async move { reg2.wait_empty(Duration::from_secs(5)).await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        reg.remove(&a);
        assert!(waiter.await.expect("join"));
        assert!(reg.wait_empty(Duration::from_millis(1)).await);
    }
}
