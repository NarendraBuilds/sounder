//! A running set of streams: the master clock (virtual mic, monitor in monitor-only mode, or a
//! timer when no output is open), the microphone and the separate monitor. Each is watched and
//! restarted independently with backoff; while the master device is down a timer keeps the
//! engine (monitor, clip lifetimes, events) running.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use sounder_model::{AudioSettings, ENGINE_SAMPLE_RATE, EngineStatus};

use super::select::{Selection, select_devices};
use crate::core::CoreCell;
use crate::devices::{DeviceSnapshot, find_device};
use crate::io::{self, Attach, AttachPort, BlockSource, CaptureTap, E_STALLED, OpenedStream, Role, StreamHealth, TimerDriver};
use crate::resampler::DriftResampler;

/// A stream whose callback count does not move for this long is considered dead.
const STALL_AFTER: Duration = Duration::from_secs(2);
/// Running this long without trouble resets the backoff.
const HEALTHY_AFTER: Duration = Duration::from_secs(5);
/// Consecutive failed opens before slowing down to [`PARKED_RETRY`] (a device change retries
/// at once).
const MAX_OPEN_ATTEMPTS: u32 = 5;
/// Retry delays after the 1st, 2nd, … failure.
const BACKOFF: [Duration; 5] = [
    Duration::from_millis(300),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
];
/// Retry delay once [`BACKOFF`] is exhausted.
const MAX_BACKOFF: Duration = Duration::from_secs(10);
/// Retry period of a parked stream. A device held in exclusive mode by another app stays in
/// the device list, so waiting for a list change alone would never retry it.
const PARKED_RETRY: Duration = Duration::from_secs(30);
/// Open error for a selected device that is not enumerated (any more).
const E_NOT_FOUND: &str = "device not found";
/// Device list polling period (hot-plug detection).
pub(crate) const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Delay before retry number `failures` (1-based).
pub(crate) fn backoff(failures: u32) -> Duration {
    match failures {
        0 => Duration::ZERO,
        n => BACKOFF.get(n as usize - 1).copied().unwrap_or(MAX_BACKOFF),
    }
}

/// What clocks the engine; dropping it stops the callbacks (the fields are held for `Drop`).
enum Driver {
    /// A cpal output stream.
    Stream { _stream: cpal::Stream },
    /// The fallback timer thread.
    Timer { _timer: TimerDriver },
}

/// An open stream (or the timer clock).
struct Live {
    driver: Driver,
    health: Arc<StreamHealth>,
    rate: u32,
    frames: u32,
    seen: u64,
    seen_at: Instant,
    opened_at: Instant,
}

impl Live {
    fn new(driver: Driver, health: Arc<StreamHealth>, rate: u32, frames: u32, now: Instant) -> Self {
        Self { driver, health, rate: rate.max(1), frames, seen: 0, seen_at: now, opened_at: now }
    }

    fn from_opened<X>(o: OpenedStream<X>, now: Instant) -> (Self, X) {
        tracing::info!(rate = o.rate, channels = o.channels, frames = o.frames, format = ?o.format, "audio stream running");
        (Self::new(Driver::Stream { _stream: o.stream }, o.health, o.rate, o.frames, now), o.extra)
    }

    fn is_device(&self) -> bool {
        matches!(self.driver, Driver::Stream { .. })
    }

    /// Failure reason, if the stream died or stalled.
    fn check(&mut self, now: Instant) -> Option<&'static str> {
        if let Some(reason) = self.health.failure() {
            return Some(reason);
        }
        let callbacks = self.health.callbacks();
        if callbacks != self.seen {
            self.seen = callbacks;
            self.seen_at = now;
            None
        } else if now.duration_since(self.seen_at) > STALL_AFTER {
            self.health.fail(E_STALLED);
            self.health.failure()
        } else {
            None
        }
    }

    /// Callback length in ms.
    fn buffer_ms(&self) -> f32 {
        self.frames as f32 * 1000.0 / self.rate as f32
    }
}

/// Retry bookkeeping of one stream.
#[derive(Debug, Default)]
struct Retry {
    failures: u32,
    open_failures: u32,
    next_at: Option<Instant>,
    parked: bool,
}

impl Retry {
    fn due(&self, now: Instant) -> bool {
        self.next_at.is_some_and(|t| now >= t)
    }

    fn open_failed(&mut self, now: Instant) {
        self.failures = self.failures.saturating_add(1);
        self.open_failures += 1;
        if self.open_failures >= MAX_OPEN_ATTEMPTS {
            self.parked = true;
            self.next_at = Some(now + PARKED_RETRY);
        } else {
            self.next_at = Some(now + backoff(self.failures));
        }
    }

    fn runtime_failed(&mut self, now: Instant) {
        self.failures = self.failures.saturating_add(1);
        self.open_failures = 0;
        self.parked = false;
        self.next_at = Some(now + backoff(self.failures));
    }

    fn opened(&mut self) {
        self.open_failures = 0;
        self.parked = false;
        self.next_at = None;
    }

    /// Try again now (a device appeared, or the selection changed).
    fn reset(&mut self, now: Instant) {
        *self = Self { next_at: Some(now), ..Self::default() };
    }
}

/// One stream position (master, microphone or monitor).
#[derive(Default)]
struct Slot {
    live: Option<Live>,
    retry: Retry,
    error: Option<String>,
}

impl Slot {
    fn fail_open(&mut self, label: &str, err: &str, now: Instant) {
        self.retry.open_failed(now);
        let tail = if !self.retry.parked {
            "retrying".to_owned()
        } else if err == E_NOT_FOUND {
            "waiting for the device to come back".to_owned()
        } else {
            // Present but unopenable: most often another app holds it in exclusive mode.
            format!(
                "retrying every {} s; if another app uses it in exclusive mode, close that app or turn off \
                 \"Allow applications to take exclusive control\" in the device's Windows sound properties",
                PARKED_RETRY.as_secs()
            )
        };
        self.error = Some(format!("{label}: {err} ({tail})"));
    }
}

fn role_label(role: Role) -> &'static str {
    match role {
        Role::Virtual => "virtual output",
        Role::Monitor => "monitor",
        Role::Discard => "engine clock",
    }
}

/// Inputs to the status computation that live outside the session.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StatusInputs {
    /// Voice-path DSP latency published by the graph, samples.
    pub(crate) graph_latency_samples: usize,
    /// Latency of the installed voice chain, ms.
    pub(crate) chain_latency_ms: f32,
}

/// The streams of one `Engine::start`.
pub(crate) struct Session {
    core: Arc<CoreCell>,
    block: usize,
    headless: bool,
    settings: AudioSettings,
    snapshot: DeviceSnapshot,
    selection: Selection,
    master: Slot,
    master_role: Role,
    port: Option<AttachPort>,
    capture: Slot,
    capture_target: usize,
    monitor: Slot,
    base_xruns: u32,
    last_poll: Instant,
}

impl Session {
    /// Open everything for `settings` (`host` is `None` in headless mode).
    pub(crate) fn start(core: Arc<CoreCell>, block: usize, settings: AudioSettings, host: Option<&cpal::Host>, now: Instant) -> Self {
        let headless = host.is_none();
        let snapshot = host.map(DeviceSnapshot::take).unwrap_or_default();
        let selection = if headless { Selection::default() } else { select_devices(&settings, &snapshot) };
        for note in &selection.notes {
            tracing::info!(note = %note, "device selection");
        }
        let mut s = Self {
            core,
            block: block.max(1),
            headless,
            settings,
            snapshot,
            selection,
            master: Slot::default(),
            master_role: Role::Discard,
            port: None,
            capture: Slot::default(),
            capture_target: 0,
            monitor: Slot::default(),
            base_xruns: 0,
            last_poll: now,
        };
        s.rebuild(host, now, true);
        s
    }

    /// Whether some driver (device or timer) is running engine blocks.
    pub(crate) fn has_driver(&self) -> bool {
        self.master.live.is_some()
    }

    /// Stop every stream.
    pub(crate) fn shutdown(&mut self) {
        self.teardown();
    }

    fn take_live(&mut self, which: Which) {
        let slot = self.slot_mut(which);
        if let Some(live) = slot.live.take() {
            let x = live.health.xruns();
            drop(live);
            self.base_xruns = self.base_xruns.wrapping_add(x);
        }
    }

    fn slot_mut(&mut self, which: Which) -> &mut Slot {
        match which {
            Which::Master => &mut self.master,
            Which::Capture => &mut self.capture,
            Which::Monitor => &mut self.monitor,
        }
    }

    fn teardown(&mut self) {
        self.take_live(Which::Capture);
        self.take_live(Which::Monitor);
        self.take_live(Which::Master);
        self.port = None;
    }

    /// Stop everything, then open master, monitor and microphone. With `try_device = false`
    /// the master starts on the timer clock and the device is retried later.
    fn rebuild(&mut self, host: Option<&cpal::Host>, now: Instant, try_device: bool) {
        self.teardown();
        let opened = if try_device { self.open_master_device(host, now) } else { None };
        match opened {
            Some((o, role)) => self.install_master(o, role, now),
            None => self.start_timer(now),
        }
        self.open_monitor(host, now);
        self.open_capture(host, now);
    }

    fn open_master_device(&mut self, host: Option<&cpal::Host>, now: Instant) -> Option<(OpenedStream<AttachPort>, Role)> {
        let host = host?;
        let (name, role) = self.selection.master().map(|(n, r)| (n.to_owned(), r))?;
        let result = find_device(host, false, &name)
            .ok_or_else(|| E_NOT_FOUND.to_owned())
            .and_then(|d| io::open_master(&d, self.settings.buffer_ms, &self.core, self.block, role));
        match result {
            Ok(o) => {
                self.master.retry.opened();
                self.master.error = None;
                Some((o, role))
            }
            Err(e) => {
                tracing::warn!(device = %name, error = %e, "cannot open output device");
                self.master.fail_open(role_label(role), &e, now);
                None
            }
        }
    }

    fn install_master(&mut self, o: OpenedStream<AttachPort>, role: Role, now: Instant) {
        let (live, port) = Live::from_opened(o, now);
        self.master.live = Some(live);
        self.port = Some(port);
        self.master_role = role;
    }

    fn start_timer(&mut self, now: Instant) {
        let (src, port) = BlockSource::new(Arc::clone(&self.core), self.block, Role::Discard);
        let health = Arc::new(StreamHealth::default());
        match TimerDriver::start(src, self.block, ENGINE_SAMPLE_RATE, Arc::clone(&health)) {
            Ok(timer) => {
                self.master.live = Some(Live::new(Driver::Timer { _timer: timer }, health, ENGINE_SAMPLE_RATE, self.block as u32, now));
                self.port = Some(port);
            }
            Err(e) => {
                tracing::error!(error = %e, "cannot start the engine clock thread");
                self.master.error = Some(format!("engine clock: {e}"));
                self.port = None;
            }
        }
        self.master_role = Role::Discard;
    }

    /// Engine samples the master pulls per callback.
    fn master_burst(&self) -> usize {
        match self.master.live.as_ref() {
            Some(l) if l.is_device() => io::master_burst(l.frames, l.rate, self.block),
            _ => self.block,
        }
    }

    fn open_capture(&mut self, host: Option<&cpal::Host>, now: Instant) {
        let (Some(host), Some(name)) = (host, self.selection.input.clone()) else { return };
        if self.port.is_none() {
            return;
        }
        let burst = self.master_burst();
        let result = find_device(host, true, &name)
            .ok_or_else(|| E_NOT_FOUND.to_owned())
            .and_then(|d| io::open_capture(&d, self.settings.buffer_ms));
        let o = match result {
            Ok(o) => o,
            Err(e) => {
                tracing::warn!(device = %name, error = %e, "cannot open microphone");
                self.capture.fail_open("microphone", &e, now);
                return;
            }
        };
        let target = io::capture_target(o.frames as usize, o.rate, burst);
        let rate = o.rate;
        let health = Arc::clone(&o.health);
        let (live, feed) = Live::from_opened(o, now);
        let resampler = DriftResampler::new(rate, ENGINE_SAMPLE_RATE, target).with_arrival(feed.arrival);
        let tap = CaptureTap { ring: feed.ring, resampler, health };
        let attached = self.port.as_mut().is_some_and(|p| p.attach(Attach::Capture(tap)));
        if attached {
            self.capture.live = Some(live);
            self.capture.retry.opened();
            self.capture.error = None;
            self.capture_target = target;
        } else {
            self.capture.fail_open("microphone", "engine busy", now);
        }
    }

    fn open_monitor(&mut self, host: Option<&cpal::Host>, now: Instant) {
        let (Some(host), Some(name)) = (host, self.selection.separate_monitor().map(str::to_owned)) else { return };
        if self.port.is_none() {
            return;
        }
        let burst = self.master_burst();
        let result = find_device(host, false, &name)
            .ok_or_else(|| E_NOT_FOUND.to_owned())
            .and_then(|d| io::open_monitor(&d, self.settings.buffer_ms, self.block));
        let o = match result {
            Ok(o) => o,
            Err(e) => {
                tracing::warn!(device = %name, error = %e, "cannot open monitor");
                self.monitor.fail_open("monitor", &e, now);
                return;
            }
        };
        let target = io::monitor_target(burst, o.frames as usize, o.rate);
        let (live, feed) = Live::from_opened(o, now);
        feed.target.store(target as u32, Ordering::Relaxed);
        let attached = self.port.as_mut().is_some_and(|p| p.attach(Attach::Monitor(feed.tap)));
        if attached {
            self.monitor.live = Some(live);
            self.monitor.retry.opened();
            self.monitor.error = None;
        } else {
            self.monitor.fail_open("monitor", "engine busy", now);
        }
    }

    /// Watch health, retry failed streams and poll for device changes. Returns `true` when the
    /// device list changed.
    pub(crate) fn tick(&mut self, host: Option<&cpal::Host>, now: Instant) -> bool {
        if let Some(port) = self.port.as_mut() {
            port.collect_returned();
        }
        self.check_master(host, now);
        self.check_side(Which::Capture, host, now);
        self.check_side(Which::Monitor, host, now);
        self.poll_devices(host, now)
    }

    fn check_master(&mut self, host: Option<&cpal::Host>, now: Instant) {
        let failure = self.master.live.as_mut().and_then(|l| l.check(now).map(|r| (r, l.is_device())));
        if let Some((reason, was_device)) = failure {
            tracing::warn!(reason, "output stream failed");
            let label = role_label(self.master_role);
            self.master.retry.runtime_failed(now);
            self.master.error = Some(format!("{label}: {reason} (retrying)"));
            // Keep the engine running on the timer while the device is retried.
            self.rebuild(host, now, false);
            if !was_device {
                self.master.retry.next_at = Some(now);
            }
            return;
        }
        if let Some(l) = self.master.live.as_ref()
            && l.is_device()
            && now.duration_since(l.opened_at) > HEALTHY_AFTER
        {
            self.master.retry.failures = 0;
        }
        let on_timer = self.master.live.as_ref().is_none_or(|l| !l.is_device());
        if on_timer && !self.headless && self.selection.master().is_some() && self.master.retry.due(now) {
            // Open the device first so the microphone and monitor are only interrupted if it works.
            if let Some((o, role)) = self.open_master_device(host, now) {
                self.teardown();
                self.install_master(o, role, now);
                self.open_monitor(host, now);
                self.open_capture(host, now);
            }
        }
    }

    fn check_side(&mut self, which: Which, host: Option<&cpal::Host>, now: Instant) {
        let label = if which == Which::Capture { "microphone" } else { "monitor" };
        let slot = self.slot_mut(which);
        if let Some(reason) = slot.live.as_mut().and_then(|l| l.check(now)) {
            tracing::warn!(stream = label, reason, "stream failed");
            slot.retry.runtime_failed(now);
            slot.error = Some(format!("{label}: {reason} (retrying)"));
            self.take_live(which);
            return;
        }
        if let Some(l) = slot.live.as_ref()
            && now.duration_since(l.opened_at) > HEALTHY_AFTER
        {
            slot.retry.failures = 0;
        }
        if slot.live.is_none() && slot.retry.due(now) {
            match which {
                Which::Capture => self.open_capture(host, now),
                _ => self.open_monitor(host, now),
            }
        }
    }

    fn poll_devices(&mut self, host: Option<&cpal::Host>, now: Instant) -> bool {
        let Some(host) = host else { return false };
        if self.headless || now.duration_since(self.last_poll) < POLL_INTERVAL {
            return false;
        }
        self.last_poll = now;
        let snapshot = DeviceSnapshot::take(host);
        if snapshot == self.snapshot {
            return false;
        }
        tracing::info!("audio devices changed");
        self.snapshot = snapshot;
        let selection = select_devices(&self.settings, &self.snapshot);
        let old = std::mem::replace(&mut self.selection, selection);
        if old.master() != self.selection.master() {
            self.master.retry.reset(now);
            self.capture.retry.reset(now);
            self.monitor.retry.reset(now);
            self.rebuild(Some(host), now, true);
            return true;
        }
        if old.separate_monitor() != self.selection.separate_monitor() {
            self.take_live(Which::Monitor);
            self.monitor.retry.reset(now);
            self.monitor.error = None;
            self.open_monitor(Some(host), now);
        }
        if old.input != self.selection.input {
            self.take_live(Which::Capture);
            self.capture.retry.reset(now);
            self.capture.error = None;
            self.open_capture(Some(host), now);
        }
        // Devices that gave up waiting get another chance.
        for slot in [&mut self.master, &mut self.capture, &mut self.monitor] {
            if slot.retry.parked {
                slot.retry.reset(now);
            }
        }
        true
    }

    /// Current status.
    pub(crate) fn status(&self, inputs: StatusInputs) -> EngineStatus {
        let master_dev = self.master.live.as_ref().filter(|l| l.is_device());
        let input_ok = self.capture.live.as_ref().is_some_and(|l| l.health.failure().is_none());
        let virtual_output_ok = master_dev.is_some() && self.master_role == Role::Virtual;
        let monitor_ok = (master_dev.is_some() && self.master_role == Role::Monitor) || self.monitor.live.is_some();
        let xruns = [&self.master, &self.capture, &self.monitor]
            .iter()
            .filter_map(|s| s.live.as_ref())
            .fold(self.base_xruns, |acc, l| acc.wrapping_add(l.health.xruns()));
        let mut latency = inputs.graph_latency_samples as f32 * 1000.0 / ENGINE_SAMPLE_RATE as f32;
        if let Some(c) = self.capture.live.as_ref() {
            // The ring holds the target net of the capture's last burst, i.e. half a burst more
            // on average.
            let ring_mean = self.capture_target as f32 + c.frames as f32 * 0.5;
            latency += c.buffer_ms() + ring_mean * 1000.0 / c.rate as f32;
        }
        if let Some(m) = master_dev {
            latency += m.buffer_ms();
        }
        let messages: Vec<&str> = [&self.master.error, &self.capture.error, &self.monitor.error]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .chain(self.selection.notes.iter().map(String::as_str))
            .collect();
        EngineStatus {
            running: true,
            input_device: self.selection.input.clone(),
            virtual_output_device: self.selection.virtual_out.clone(),
            monitor_device: self.selection.monitor.clone(),
            input_ok,
            virtual_output_ok,
            monitor_ok,
            estimated_latency_ms: latency,
            chain_latency_ms: inputs.chain_latency_ms,
            xruns,
            last_error: (!messages.is_empty()).then(|| messages.join("; ")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    Master,
    Capture,
    Monitor,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.teardown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{COMMAND_RING, EngineCore};
    use crate::graph::{AudioGraph, GraphConfig, GraphSettings};

    #[test]
    fn backoff_schedule() {
        let secs: Vec<f32> = (1..=7).map(|n| backoff(n).as_secs_f32()).collect();
        assert_eq!(secs, vec![0.3, 1.0, 2.0, 4.0, 8.0, 10.0, 10.0]);
        assert_eq!(backoff(0), Duration::ZERO);
    }

    #[test]
    fn retry_parks_after_repeated_open_failures() {
        let now = Instant::now();
        let mut r = Retry::default();
        for _ in 0..MAX_OPEN_ATTEMPTS - 1 {
            r.open_failed(now);
            assert!(!r.parked);
        }
        r.open_failed(now);
        assert!(r.parked);
        r.reset(now);
        assert!(r.due(now));
        r.runtime_failed(now);
        assert!(!r.due(now));
        assert!(r.due(now + Duration::from_millis(300)));
    }

    #[test]
    fn parked_stream_keeps_retrying_slowly_without_a_device_change() {
        // A device held in exclusive mode by another app stays enumerated, so the device list
        // never changes: the parked slot must still be retried on its own.
        let now = Instant::now();
        let mut r = Retry::default();
        for _ in 0..MAX_OPEN_ATTEMPTS {
            r.open_failed(now);
        }
        assert!(r.parked);
        assert!(!r.due(now + MAX_BACKOFF));
        assert!(r.due(now + PARKED_RETRY));
        // Failing again stays parked and schedules the next slow retry.
        let later = now + PARKED_RETRY;
        r.open_failed(later);
        assert!(r.parked);
        assert!(!r.due(later + MAX_BACKOFF));
        assert!(r.due(later + PARKED_RETRY));
        r.opened();
        assert!(!r.parked && !r.due(later + PARKED_RETRY * 2));
    }

    #[test]
    fn parked_message_tells_missing_from_busy_devices() {
        let now = Instant::now();
        let mut missing = Slot::default();
        let mut busy = Slot::default();
        for _ in 0..MAX_OPEN_ATTEMPTS - 1 {
            missing.fail_open("microphone", E_NOT_FOUND, now);
            busy.fail_open("microphone", "The requested device is temporarily busy.", now);
        }
        assert!(busy.error.as_deref().is_some_and(|e| e.ends_with("(retrying)")), "{:?}", busy.error);
        missing.fail_open("microphone", E_NOT_FOUND, now);
        busy.fail_open("microphone", "The requested device is temporarily busy.", now);
        let missing = missing.error.unwrap_or_default();
        let busy = busy.error.unwrap_or_default();
        assert!(missing.contains("waiting for the device to come back"), "{missing}");
        assert!(busy.contains("exclusive mode") && busy.contains("retrying every 30 s"), "{busy}");
        assert!(!busy.contains("waiting for the device"), "{busy}");
    }

    #[test]
    fn headless_session_runs_on_the_timer() {
        let (graph, _ch) = AudioGraph::new(GraphConfig::default(), &GraphSettings::default());
        let (_tx, rx) = rtrb::RingBuffer::new(COMMAND_RING);
        let core = Arc::new(CoreCell::new(EngineCore::new(graph, rx)));
        let now = Instant::now();
        let mut s = Session::start(core, 480, AudioSettings::default(), None, now);
        assert!(s.has_driver());
        let status = s.status(StatusInputs { graph_latency_samples: 480, chain_latency_ms: 0.0 });
        assert!(status.running);
        assert!(!status.input_ok && !status.virtual_output_ok && !status.monitor_ok);
        assert_eq!(status.last_error, None);
        assert!((status.estimated_latency_ms - 10.0).abs() < 1e-3);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!s.tick(None, Instant::now()));
        assert!(s.master.live.as_ref().is_some_and(|l| l.health.callbacks() > 0), "timer runs blocks");
        s.shutdown();
        assert!(!s.has_driver());
    }
}
