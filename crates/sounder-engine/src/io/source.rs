//! The block pump shared by the master output callback and the timer driver: pulls the mic
//! from the capture ring, runs one engine block and feeds the monitor ring.

use std::sync::Arc;

use rtrb::{Consumer, Producer, RingBuffer};

use super::health::StreamHealth;
use crate::core::{CoreCell, EngineCore};
use crate::resampler::{ArrivalClock, DriftResampler};

/// Capture side handed to the master once the input stream is open.
pub(crate) struct CaptureTap {
    /// Mono mic samples at the capture device rate.
    pub(crate) ring: Consumer<f32>,
    /// Capture rate → engine rate, drift-compensated.
    pub(crate) resampler: DriftResampler,
    /// Health of the capture stream (ring underruns are counted there).
    pub(crate) health: Arc<StreamHealth>,
}

/// Monitor side handed to the master once the monitor stream is open.
pub(crate) struct MonitorTap {
    /// Engine-rate mono samples for the monitor stream.
    pub(crate) ring: Producer<f32>,
    /// Stamped after every push; read by the monitor stream's resampler.
    pub(crate) arrival: Arc<ArrivalClock>,
}

/// Late-bound parts of a [`BlockSource`] (streams opened after the master).
pub(crate) enum Attach {
    /// The mic.
    Capture(CaptureTap),
    /// The monitor ring.
    Monitor(MonitorTap),
}

/// Which engine output the driver itself plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// The driver is the virtual-mic device.
    Virtual,
    /// The driver is the monitor device (monitor-only mode).
    Monitor,
    /// Nothing is played (timer driver).
    Discard,
}

/// Pending attachments a source can hold.
const ATTACH_RING: usize = 4;

/// Control-side handle of a [`BlockSource`] living in an audio callback.
pub(crate) struct AttachPort {
    tx: Producer<Attach>,
    returned: Consumer<Attach>,
}

impl AttachPort {
    /// Hand a capture tap or monitor ring to the source (replacing the previous one). Returns
    /// `false` (and drops `a` here) when the source has not picked up earlier attachments.
    pub(crate) fn attach(&mut self, a: Attach) -> bool {
        self.tx.push(a).is_ok()
    }

    /// Drop the attachments the source replaced (their buffers are freed here, not on the
    /// audio thread).
    pub(crate) fn collect_returned(&mut self) {
        while self.returned.pop().is_ok() {}
    }
}

/// Produces engine output sample by sample, running a block whenever the previous one is used up.
pub(crate) struct BlockSource {
    core: Arc<CoreCell>,
    attach: Consumer<Attach>,
    returns: Producer<Attach>,
    capture: Option<CaptureTap>,
    monitor: Option<MonitorTap>,
    mic: Vec<f32>,
    virt: Vec<f32>,
    mon: Vec<f32>,
    pos: usize,
    role: Role,
    /// Whether this driver's audio thread has run [`EngineCore::prime_thread`].
    primed: bool,
}

impl BlockSource {
    /// A source running `block`-sample engine blocks; attach capture/monitor later through
    /// the returned port.
    pub(crate) fn new(core: Arc<CoreCell>, block: usize, role: Role) -> (Self, AttachPort) {
        let (tx, rx) = RingBuffer::new(ATTACH_RING);
        let (ret_tx, ret_rx) = RingBuffer::new(ATTACH_RING * 2);
        let block = block.max(1);
        let src = Self {
            core,
            attach: rx,
            returns: ret_tx,
            capture: None,
            monitor: None,
            mic: vec![0.0; block],
            virt: vec![0.0; block],
            mon: vec![0.0; block],
            pos: block,
            role,
            primed: false,
        };
        (src, AttachPort { tx, returned: ret_rx })
    }

    fn poll_attach(&mut self) {
        while let Ok(a) = self.attach.pop() {
            let old = match a {
                Attach::Capture(tap) => self.capture.replace(tap).map(Attach::Capture),
                Attach::Monitor(tap) => self.monitor.replace(tap).map(Attach::Monitor),
            };
            if let Some(old) = old {
                // The return ring is twice the attach ring and drained by the worker every
                // tick, so this cannot realistically fail; if it did, the old end is dropped here.
                let _ = self.returns.push(old);
            }
        }
    }

    /// Run one engine block.
    pub(crate) fn run_block(&mut self) {
        self.poll_attach();
        match self.capture.as_mut() {
            Some(tap) => {
                let before = tap.resampler.xruns();
                tap.resampler.process(&mut tap.ring, &mut self.mic);
                if tap.resampler.xruns() != before {
                    tap.health.add_xrun();
                }
            }
            None => self.mic.fill(0.0),
        }
        if !self.primed {
            // The source lives on its driver's audio thread; per-thread DSP caches are allocated
            // here once instead of on the first block that needs them (the next stream re-primes).
            self.primed = self.core.try_with(EngineCore::prime_thread).is_some();
        }
        let (mic, virt, mon) = (&self.mic, &mut self.virt, &mut self.mon);
        if self.core.try_with(|core| core.process(mic, virt, mon)).is_none() {
            virt.fill(0.0);
            mon.fill(0.0);
        }
        if let Some(tap) = self.monitor.as_mut() {
            let n = tap.ring.slots().min(self.mon.len());
            if n > 0
                && let Ok(chunk) = tap.ring.write_chunk_uninit(n)
            {
                chunk.fill_from_iter(self.mon.iter().copied());
                tap.arrival.note_push(n);
            }
        }
        self.pos = 0;
    }

    /// Next output sample for this driver's role.
    #[inline]
    pub(crate) fn next_sample(&mut self) -> f32 {
        if self.pos >= self.virt.len() {
            self.run_block();
        }
        let s = match self.role {
            Role::Virtual => self.virt[self.pos],
            Role::Monitor => self.mon[self.pos],
            Role::Discard => 0.0,
        };
        self.pos += 1;
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{COMMAND_RING, EngineCore};
    use crate::graph::{AudioGraph, GraphConfig, GraphSettings};
    use sounder_model::GateMode;

    fn core() -> Arc<CoreCell> {
        let settings = GraphSettings { gate_mode: GateMode::AlwaysOpen, noise_suppression: false, ..GraphSettings::default() };
        let (graph, _ch) = AudioGraph::new(GraphConfig::default(), &settings);
        let (_tx, rx) = RingBuffer::new(COMMAND_RING);
        Arc::new(CoreCell::new(EngineCore::new(graph, rx)))
    }

    #[test]
    fn mic_flows_through_capture_ring_to_monitor_ring() {
        let core = core();
        let (mut src, mut attach) = BlockSource::new(Arc::clone(&core), 480, Role::Virtual);
        let (mut cap_tx, cap_rx) = RingBuffer::new(8192);
        let (mon_tx, mon_rx) = RingBuffer::new(16_384);
        let health = Arc::new(StreamHealth::default());
        let tap = CaptureTap { ring: cap_rx, resampler: DriftResampler::new(48_000, 48_000, 960), health };
        assert!(attach.attach(Attach::Capture(tap)));
        let arrival = ArrivalClock::shared(48_000);
        let mon = MonitorTap { ring: mon_tx, arrival: Arc::clone(&arrival) };
        assert!(attach.attach(Attach::Monitor(mon)));
        let mut last = 0.0;
        for _ in 0..20 {
            for _ in 0..480 {
                let _ = cap_tx.push(0.25);
            }
            for _ in 0..480 {
                last = src.next_sample();
            }
        }
        assert!((last - 0.25).abs() < 0.01, "virtual mic carries the mic: {last}");
        assert_eq!(mon_rx.slots(), 480 * 20, "monitor ring is fed");
        assert!(arrival.pending() > 0.0, "monitor pushes are stamped");

        // Replacing the monitor ring hands the old one back to the control side.
        let (mon_tx2, _mon_rx2) = RingBuffer::new(1024);
        let mon2 = MonitorTap { ring: mon_tx2, arrival: ArrivalClock::shared(48_000) };
        assert!(attach.attach(Attach::Monitor(mon2)));
        for _ in 0..480 {
            src.next_sample();
        }
        assert_eq!(src.returns.slots(), ATTACH_RING * 2 - 1, "old ring returned");
        attach.collect_returned();
        assert_eq!(src.returns.slots(), ATTACH_RING * 2);
    }

    #[test]
    fn busy_core_yields_silence() {
        let core = core();
        let (mut src, _attach) = BlockSource::new(Arc::clone(&core), 480, Role::Monitor);
        let s = core.try_with(|_| src.next_sample());
        assert_eq!(s, Some(0.0));
    }
}
