//! One WebSocket connection: authentication, command dispatch, heartbeats and the close handshake.
//!
//! Each connection has two tasks. The *reader* (this module's [`run`]) authenticates the client,
//! dispatches commands and enforces the auth/idle timeouts. The *writer* drains the connection's
//! bounded outbound queue, sends RTT pings and the close frame. Everything else (broadcasts,
//! revocation, shutdown) talks to the connection through its [`Conn`] in the registry.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use sounder_model::deck::{ClientMsg, ErrorCode, ServerMsg, close_code};
use sounder_model::{DECK_PROTOCOL_VERSION, DeviceId};
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior};

use crate::pairing::PairOutcome;
use crate::protocol::{self, Incoming};
use crate::registry::{AuthRefused, CLOSE_INTERNAL, CLOSE_NORMAL, CLOSE_TRY_AGAIN, Conn, InsertError, Outbound};
use crate::shared::{Shared, now_ms};
use crate::PressedClip;

/// `preview` requests rendered concurrently per connection; further ones are handled in line.
const MAX_CONCURRENT_PREVIEWS: usize = 2;
/// Longest device name / platform string passed to the app (chars).
const MAX_LABEL_CHARS: usize = 64;
/// Pong replies slower than this are ignored (stale or bogus payloads).
const MAX_RTT: Duration = Duration::from_secs(60);
/// Most clips remembered as pressed per connection (more than any number of fingers).
const MAX_PRESSED: usize = 32;

/// Serve one upgraded WebSocket until it closes.
pub(crate) async fn run(socket: WebSocket, shared: Arc<Shared>) {
    let (mut sink, stream) = socket.split();
    let (conn, rx) = match shared.registry.insert() {
        Ok(registered) => registered,
        Err(e) => {
            let (code, reason) = match e {
                InsertError::Stopped => (close_code::GOING_AWAY, "server shutting down"),
                InsertError::Full => (CLOSE_TRY_AGAIN, "too many connections"),
            };
            tracing::debug!(?e, "refusing deck connection");
            let _ = tokio::time::timeout(shared.timeouts.close_grace, sink.send(close_message(code, reason))).await;
            return;
        }
    };
    tracing::debug!(conn = conn.id(), "deck connection opened");
    let writer = tokio::spawn(write_loop(sink, rx, conn.clone(), shared.timeouts.ping_interval));
    let mut session = Session {
        shared,
        conn,
        device_id: None,
        previews: Arc::new(Semaphore::new(MAX_CONCURRENT_PREVIEWS)),
        pressed: Vec::new(),
    };
    let mut io = Io { stream, writer, writer_done: false, peer_closed: false };
    session.read_loop(&mut io).await;
    session.wind_down(io).await;
}

/// A close frame; code 0 (no code recorded) becomes a normal closure.
fn close_message(code: u16, reason: &'static str) -> Message {
    let code = if code == 0 { CLOSE_NORMAL } else { code };
    Message::Close(Some(CloseFrame { code, reason: Utf8Bytes::from_static(reason) }))
}

/// The writer task: queued frames, RTT pings and finally the close frame.
async fn write_loop(
    mut sink: SplitSink<WebSocket, Message>,
    mut rx: mpsc::Receiver<Outbound>,
    conn: Arc<Conn>,
    ping_every: Duration,
) {
    let mut ping = tokio::time::interval_at(Instant::now() + ping_every, ping_every);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let next = tokio::select! {
            biased;
            () = conn.killed() => Some(close_message(conn.close_code(), "")),
            out = rx.recv() => match out {
                Some(Outbound::Text(text)) => Some(Message::Text(text)),
                Some(Outbound::Close(code, reason)) => Some(close_message(code, reason)),
                None => return,
            },
            _ = ping.tick() => conn
                .is_active()
                .then(|| Message::Ping(Bytes::copy_from_slice(&conn.elapsed_micros().to_be_bytes()))),
        };
        let Some(msg) = next else { continue };
        let is_close = matches!(msg, Message::Close(_));
        if let Err(e) = sink.send(msg).await {
            tracing::debug!(conn = conn.id(), error = %e, "deck socket write failed");
            conn.kill(CLOSE_NORMAL);
            return;
        }
        if is_close {
            return;
        }
    }
}

/// The reader's half of the socket plus the writer task.
struct Io {
    stream: SplitStream<WebSocket>,
    writer: JoinHandle<()>,
    writer_done: bool,
    peer_closed: bool,
}

struct Session {
    shared: Arc<Shared>,
    conn: Arc<Conn>,
    /// Set once `hello`/`pair` succeeded.
    device_id: Option<DeviceId>,
    previews: Arc<Semaphore>,
    /// Clips played and not yet released or stopped on this connection, oldest first.
    pressed: Vec<PressedClip>,
}

impl Session {
    /// Read frames until the connection closes or a close is initiated.
    async fn read_loop(&mut self, io: &mut Io) {
        let auth_deadline = Instant::now() + self.shared.timeouts.auth;
        let mut last_rx = Instant::now();
        loop {
            let deadline =
                if self.device_id.is_some() { last_rx + self.shared.timeouts.idle } else { auth_deadline };
            tokio::select! {
                biased;
                () = self.conn.closing() => return,
                _ = &mut io.writer => {
                    io.writer_done = true;
                    return;
                }
                () = tokio::time::sleep_until(deadline) => {
                    self.on_timeout();
                    return;
                }
                frame = io.stream.next() => {
                    let msg = match frame {
                        Some(Ok(msg)) => msg,
                        Some(Err(e)) => {
                            tracing::debug!(conn = self.conn.id(), error = %e, "deck socket read failed");
                            return;
                        }
                        None => return,
                    };
                    // Any frame (including pongs to our pings) counts as activity.
                    last_rx = Instant::now();
                    match msg {
                        Message::Text(text) => self.on_text(text.as_str()).await,
                        Message::Pong(payload) => self.on_pong(&payload),
                        Message::Close(_) => {
                            io.peer_closed = true;
                            return;
                        }
                        Message::Binary(_) | Message::Ping(_) => {}
                    }
                    if self.conn.is_closing() {
                        return;
                    }
                }
            }
        }
    }

    fn on_timeout(&self) {
        if self.device_id.is_some() {
            tracing::info!(conn = self.conn.id(), device = ?self.device_id, "deck connection idle; closing");
            self.conn.close_after(&[], CLOSE_NORMAL, "idle timeout");
        } else {
            tracing::info!(conn = self.conn.id(), "no hello/pair in time; closing");
            self.fail(
                ErrorCode::Unauthorized,
                "expected hello or pair within the time limit",
                close_code::UNAUTHORIZED,
                "authentication timeout",
            );
        }
    }

    async fn on_text(&mut self, text: &str) {
        match self.device_id.clone() {
            None => self.on_first_message(text).await,
            Some(device_id) => self.on_command(&device_id, text).await,
        }
    }

    /// Handle the first text frame: it must be `hello` or `pair`.
    async fn on_first_message(&mut self, text: &str) {
        match protocol::parse(text) {
            Incoming::Msg(ClientMsg::Hello { device_id, token, proto, .. }) => {
                if proto != DECK_PROTOCOL_VERSION {
                    return self.protocol_mismatch(u64::from(proto));
                }
                self.hello(device_id, token).await;
            }
            Incoming::Msg(ClientMsg::Pair { pairing_code, device_name, platform, proto, .. }) => {
                if proto != DECK_PROTOCOL_VERSION {
                    return self.protocol_mismatch(u64::from(proto));
                }
                self.pair(&pairing_code, &device_name, &platform).await;
            }
            Incoming::Invalid(invalid) if invalid.is_other_protocol_auth() => {
                self.protocol_mismatch(invalid.proto.unwrap_or_default());
            }
            Incoming::Invalid(invalid) if invalid.is_auth() => {
                self.fail(ErrorCode::BadRequest, &invalid.reason, close_code::UNAUTHORIZED, "unauthorized");
            }
            Incoming::Msg(_) | Incoming::Invalid(_) => self.fail(
                ErrorCode::Unauthorized,
                "the first message must be hello or pair",
                close_code::UNAUTHORIZED,
                "unauthorized",
            ),
        }
    }

    fn protocol_mismatch(&self, proto: u64) {
        tracing::info!(conn = self.conn.id(), client_proto = proto, "deck protocol mismatch");
        let message = format!("server speaks protocol {DECK_PROTOCOL_VERSION}, client sent {proto}");
        self.fail(ErrorCode::ProtocolMismatch, &message, close_code::PROTOCOL_MISMATCH, "protocol mismatch");
    }

    async fn hello(&mut self, device_id: DeviceId, token: String) {
        let backend = self.shared.backend.clone();
        let id = device_id.clone();
        match tokio::task::spawn_blocking(move || backend.verify_device(&id, &token)).await {
            Ok(true) => self.authenticated(device_id).await,
            Ok(false) => {
                tracing::info!(conn = self.conn.id(), device = %device_id, "deck hello rejected");
                self.fail(
                    ErrorCode::Unauthorized,
                    "unknown device or invalid token",
                    close_code::UNAUTHORIZED,
                    "unauthorized",
                );
            }
            Err(e) => {
                tracing::error!(error = %e, "DeckBackend::verify_device failed");
                self.fail(ErrorCode::Internal, "could not verify the device", CLOSE_INTERNAL, "internal error");
            }
        }
    }

    async fn pair(&mut self, code: &str, device_name: &str, platform: &str) {
        let outcome = self.shared.pairing.lock().attempt(code, std::time::Instant::now());
        match outcome {
            PairOutcome::Invalid => {
                tracing::info!(conn = self.conn.id(), "pairing attempt with an invalid code");
                self.fail(
                    ErrorCode::InvalidPairingCode,
                    "invalid pairing code",
                    close_code::UNAUTHORIZED,
                    "invalid pairing code",
                );
            }
            PairOutcome::Expired => {
                tracing::info!(conn = self.conn.id(), "pairing attempt after the window expired");
                self.fail(
                    ErrorCode::PairingExpired,
                    "the pairing code has expired",
                    close_code::UNAUTHORIZED,
                    "pairing expired",
                );
            }
            PairOutcome::Accepted => {
                let name = clean_label(device_name, "Unnamed device");
                let platform = clean_label(platform, "unknown");
                let backend = self.shared.backend.clone();
                match tokio::task::spawn_blocking(move || backend.register_device(&name, &platform)).await {
                    Ok(Ok((device_id, token))) => {
                        tracing::info!(conn = self.conn.id(), device = %device_id, "deck device paired");
                        let config = &self.shared.config;
                        let paired = ServerMsg::Paired {
                            device_id: device_id.clone(),
                            token,
                            server_id: config.server_id.clone(),
                            server_name: config.server_name.clone(),
                        };
                        self.reply(&paired);
                        self.authenticated(device_id).await;
                    }
                    Ok(Err(e)) => {
                        tracing::warn!(error = %e, "DeckBackend::register_device refused the device");
                        self.fail(
                            ErrorCode::Internal,
                            "could not register the device",
                            CLOSE_INTERNAL,
                            "internal error",
                        );
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "DeckBackend::register_device failed");
                        self.fail(
                            ErrorCode::Internal,
                            "could not register the device",
                            CLOSE_INTERNAL,
                            "internal error",
                        );
                    }
                }
            }
        }
    }

    /// Send `welcome`, `librarySnapshot`, `state`, then start receiving broadcasts.
    async fn authenticated(&mut self, device_id: DeviceId) {
        let config = &self.shared.config;
        let welcome = protocol::encode(&ServerMsg::Welcome {
            server_id: config.server_id.clone(),
            server_name: config.server_name.clone(),
            proto: DECK_PROTOCOL_VERSION,
            app_version: config.app_version.clone(),
            device_id: device_id.clone(),
        });
        // Broadcasts made while the snapshot is built are held back and sent right after it.
        self.conn.begin_auth();
        let backend = self.shared.backend.clone();
        let initial = tokio::task::spawn_blocking(move || {
            [protocol::encode(&backend.snapshot()), protocol::encode(&ServerMsg::State(backend.state()))]
        })
        .await;
        let [snapshot, state] = match initial {
            Ok(frames) => frames,
            Err(e) => {
                tracing::error!(error = %e, "DeckBackend::snapshot/state failed");
                return self.fail(ErrorCode::Internal, "could not load the library", CLOSE_INTERNAL, "internal error");
            }
        };
        // Queued under the registry lock so that no broadcast can overtake the snapshot.
        match self.shared.registry.authenticate(&self.conn, &device_id, &[welcome, snapshot, state]) {
            Ok(first) => {
                if first {
                    self.shared.status.connected(&device_id);
                }
                tracing::info!(conn = self.conn.id(), device = %device_id, "deck authenticated");
                self.device_id = Some(device_id);
            }
            Err(AuthRefused::Revoked) => {
                // Revoked while its token was being checked.
                tracing::info!(conn = self.conn.id(), device = %device_id, "revoked deck refused");
                self.conn.close_after(&[protocol::encode(&ServerMsg::Revoked)], close_code::REVOKED, "revoked");
            }
            Err(AuthRefused::Closed) => {}
        }
    }

    /// Remember which clips this connection holds down, so they can be released if it drops.
    /// Called after the backend handled `msg`.
    fn track_press(&mut self, msg: &ClientMsg) {
        match msg {
            ClientMsg::Play { clip_id } => {
                self.pressed.retain(|p| &p.clip_id != clip_id);
                if self.pressed.len() >= MAX_PRESSED {
                    self.pressed.remove(0);
                }
                self.pressed.push(PressedClip { clip_id: clip_id.clone(), handled_at: std::time::Instant::now() });
            }
            ClientMsg::Release { clip_id } | ClientMsg::Stop { clip_id } => self.pressed.retain(|p| &p.clip_id != clip_id),
            ClientMsg::StopAll | ClientMsg::Panic => self.pressed.clear(),
            _ => {}
        }
    }

    /// Handle a frame from an authenticated client.
    async fn on_command(&mut self, device_id: &str, text: &str) {
        let msg = match protocol::parse(text) {
            Incoming::Msg(msg) => msg,
            Incoming::Invalid(invalid) => {
                tracing::debug!(conn = self.conn.id(), reason = %invalid.reason, "bad deck message");
                return self.reply(&protocol::error(ErrorCode::BadRequest, invalid.reason, invalid.request_id));
            }
        };
        match msg {
            ClientMsg::Hello { .. } | ClientMsg::Pair { .. } => {
                self.reply(&protocol::error(ErrorCode::BadRequest, "already authenticated", None));
            }
            ClientMsg::Ping { ts } => self.reply(&ServerMsg::Pong { ts, server_ts: now_ms() }),
            ClientMsg::RequestSnapshot => {
                let backend = self.shared.backend.clone();
                match tokio::task::spawn_blocking(move || protocol::encode(&backend.snapshot())).await {
                    Ok(frame) => {
                        self.conn.send_text(frame);
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "DeckBackend::snapshot failed");
                        self.reply(&protocol::error(ErrorCode::Internal, "could not load the library", None));
                    }
                }
            }
            msg @ ClientMsg::Preview { .. } => {
                let job = dispatch(self.shared.clone(), self.conn.clone(), device_id.to_owned(), msg);
                // Previews may decode audio; run a couple concurrently so taps are not delayed,
                // and fall back to in-line handling (natural backpressure) beyond that.
                match self.previews.clone().try_acquire_owned() {
                    Ok(permit) => {
                        tokio::spawn(async move {
                            job.await;
                            drop(permit);
                        });
                    }
                    Err(_) => job.await,
                }
            }
            msg => {
                let tracked = matches!(
                    msg,
                    ClientMsg::Play { .. } | ClientMsg::Release { .. } | ClientMsg::Stop { .. } | ClientMsg::StopAll | ClientMsg::Panic
                )
                .then(|| msg.clone());
                dispatch(self.shared.clone(), self.conn.clone(), device_id.to_owned(), msg).await;
                // After the backend handled it: a press's hold began before `handled_at`.
                if let Some(msg) = tracked {
                    self.track_press(&msg);
                }
            }
        }
    }

    /// Record an RTT measurement from the pong to one of our pings.
    fn on_pong(&self, payload: &[u8]) {
        let Some(device_id) = &self.device_id else { return };
        let Ok(sent) = <[u8; 8]>::try_from(payload).map(u64::from_be_bytes) else { return };
        let Some(rtt_us) = self.conn.elapsed_micros().checked_sub(sent) else { return };
        if u128::from(rtt_us) > MAX_RTT.as_micros() {
            return;
        }
        let rtt_ms = u32::try_from(rtt_us.saturating_add(500) / 1000).unwrap_or(u32::MAX);
        self.conn.set_rtt_ms(rtt_ms);
        if self.conn.is_active() {
            self.shared.status.rtt(device_id, rtt_ms);
        }
    }

    fn reply(&self, msg: &ServerMsg) {
        self.conn.send_text(protocol::encode(msg));
    }

    /// Send an `error` and close with `close`.
    fn fail(&self, code: ErrorCode, message: &str, close: u16, reason: &'static str) {
        let frame = protocol::encode(&protocol::error(code, message, None));
        self.conn.close_after(&[frame], close, reason);
    }

    /// Finish the close handshake (bounded by the close grace period) and unregister.
    async fn wind_down(mut self, mut io: Io) {
        let grace = self.shared.timeouts.close_grace;
        // No-op if a close is already in progress (its frames are still flushed).
        self.conn.kill(CLOSE_NORMAL);
        if let Some(device_id) = self.shared.registry.release_device(&self.conn) {
            tracing::info!(conn = self.conn.id(), device = %device_id, "deck device disconnected");
            self.shared.status.disconnected(&device_id, self.conn.rtt_ms());
        }
        // A finger still on a hold-to-play tile can no longer send its release.
        if let Some(device_id) = self.device_id.take()
            && !self.pressed.is_empty()
        {
            let backend = self.shared.backend.clone();
            let pressed = std::mem::take(&mut self.pressed);
            tracing::debug!(conn = self.conn.id(), device = %device_id, clips = pressed.len(), "releasing pressed clips");
            tokio::task::spawn_blocking(move || backend.release_pressed(&device_id, pressed));
        }
        if !io.writer_done && tokio::time::timeout(grace, &mut io.writer).await.is_err() {
            tracing::debug!(conn = self.conn.id(), "deck client not reading; dropping the connection");
            io.writer.abort();
        }
        if !io.peer_closed {
            let drain = async {
                while let Some(Ok(msg)) = io.stream.next().await {
                    if matches!(msg, Message::Close(_)) {
                        break;
                    }
                }
            };
            let _ = tokio::time::timeout(grace, drain).await;
        }
        drop(io);
        self.shared.registry.remove(&self.conn);
        tracing::debug!(conn = self.conn.id(), code = self.conn.close_code(), "deck connection closed");
    }
}

/// Run a command through [`crate::DeckBackend::handle`] and send its reply, if any.
async fn dispatch(shared: Arc<Shared>, conn: Arc<Conn>, device_id: DeviceId, msg: ClientMsg) {
    let request_id = protocol::request_id(&msg);
    let backend = shared.backend.clone();
    let result =
        tokio::task::spawn_blocking(move || backend.handle(&device_id, msg).map(|reply| protocol::encode(&reply)))
            .await;
    match result {
        Ok(Some(frame)) => {
            conn.send_text(frame);
        }
        Ok(None) => {}
        Err(e) => {
            tracing::error!(error = %e, "DeckBackend::handle failed");
            conn.send_text(protocol::encode(&protocol::error(ErrorCode::Internal, "command failed", request_id)));
        }
    }
}

/// Trim, drop control characters and cap the length of a client-supplied label.
fn clean_label(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).collect();
    let cleaned: String = cleaned.trim().chars().take(MAX_LABEL_CHARS).collect();
    let cleaned = cleaned.trim_end();
    if cleaned.is_empty() { fallback.to_owned() } else { cleaned.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_cleaned() {
        assert_eq!(clean_label("  Pixel 8\n", "x"), "Pixel 8");
        assert_eq!(clean_label("\u{7}\t ", "Unnamed device"), "Unnamed device");
        assert_eq!(clean_label(&"é".repeat(100), "x").chars().count(), MAX_LABEL_CHARS);
    }

    #[test]
    fn close_without_code_is_normal() {
        match close_message(0, "") {
            Message::Close(Some(frame)) => assert_eq!(frame.code, CLOSE_NORMAL),
            other => panic!("{other:?}"),
        }
    }
}
