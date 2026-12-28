//! Sample-rate conversion at the device edges.
//!
//! * [`Interpolator`]: 4-point cubic (Catmull-Rom) interpolation over a sample stream, used for
//!   fixed-ratio conversion (engine 48 kHz → output device rate).
//! * [`DriftResampler`]: pulls from an `rtrb` ring written by another device clock and keeps the
//!   ring at a target fill by nudging the conversion ratio (PI controller, at most ±0.5 %).
//! * [`ArrivalClock`]: burst timing published by the ring's producer, so the consumer measures
//!   the fill a continuous stream would have (see the type docs).
//!
//! All are real-time safe: no allocation, locking or blocking after construction.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use rtrb::Consumer;

/// Largest relative speed correction applied by [`DriftResampler`] (±0.5 %).
pub const MAX_CORRECTION: f64 = 0.005;
/// Settling time constant of the fill controller, seconds.
pub const CONTROL_TAU_S: f64 = 2.0;
/// Smoothing of the fill measurement (removes block-burst jitter), seconds.
pub const FILL_SMOOTH_S: f64 = 0.2;

/// Bits of a packed [`ArrivalClock`] word holding the burst size.
const FRAME_BITS: u32 = 20;
const FRAME_MASK: u64 = (1 << FRAME_BITS) - 1;
/// Microsecond timestamps wrap after 2^44 µs (≈ 203 days); differences are taken modulo that.
const TIME_MASK: u64 = (1 << (64 - FRAME_BITS)) - 1;

/// When the producer of a ring last delivered a burst, and how large it was.
///
/// Device callbacks deliver audio in bursts (one device buffer at a time). The fill a consumer
/// sees at its own callback therefore depends on where the producer's last callback fell, and
/// because the two clocks drift, that position sweeps slowly: the measured fill shows a sawtooth
/// one burst high that a fill controller would mistake for clock drift. The producer calls
/// [`ArrivalClock::note_push`] after each push; the consumer subtracts [`ArrivalClock::pending`],
/// the part of the last burst a continuous stream would not have delivered yet.
///
/// Pushes that follow each other within half the previous burst's duration (several engine
/// blocks written in one device callback) count as one burst. One writer, any number of readers;
/// a single atomic word, so it is lock-free and allocation-free.
#[derive(Debug)]
pub struct ArrivalClock {
    epoch: Instant,
    rate: f64,
    last: AtomicU64,
}

impl ArrivalClock {
    /// A clock for a ring filled at `rate` samples per second (no burst seen yet).
    pub fn new(rate: u32) -> Self {
        Self { epoch: Instant::now(), rate: f64::from(rate.max(1)), last: AtomicU64::new(0) }
    }

    /// Shared handle, for a producer and a consumer on different threads.
    pub fn shared(rate: u32) -> Arc<Self> {
        Arc::new(Self::new(rate))
    }

    /// Microseconds since the clock was created (wrapping, see [`ArrivalClock::note_push_at`]).
    pub fn now_us(&self) -> u64 {
        (self.epoch.elapsed().as_micros() as u64) & TIME_MASK
    }

    /// Producer: `frames` samples were just pushed.
    pub fn note_push(&self, frames: usize) {
        self.note_push_at(frames, self.now_us());
    }

    /// [`ArrivalClock::note_push`] at an explicit time (µs on this clock's time base).
    pub fn note_push_at(&self, frames: usize, now_us: u64) {
        if frames == 0 {
            return;
        }
        let prev = self.last.load(Ordering::Relaxed);
        let (t0, f0) = unpack(prev);
        let gap_s = (now_us.wrapping_sub(t0) & TIME_MASK) as f64 * 1e-6;
        let same_burst = prev != 0 && gap_s * self.rate < f0 as f64 * 0.5;
        let total = if same_burst { f0 + frames as u64 } else { frames as u64 };
        self.last.store(pack(now_us, total), Ordering::Release);
    }

    /// Consumer: samples of the last burst a continuous stream would still owe.
    pub fn pending(&self) -> f64 {
        // Load before reading the time so the push is never "in the future".
        let v = self.last.load(Ordering::Acquire);
        self.pending_from(v, self.now_us())
    }

    /// [`ArrivalClock::pending`] at an explicit time (µs on this clock's time base).
    pub fn pending_at(&self, now_us: u64) -> f64 {
        self.pending_from(self.last.load(Ordering::Acquire), now_us)
    }

    fn pending_from(&self, v: u64, now_us: u64) -> f64 {
        if v == 0 {
            return 0.0;
        }
        let (t, frames) = unpack(v);
        let elapsed_s = (now_us.wrapping_sub(t) & TIME_MASK) as f64 * 1e-6;
        (frames as f64 - elapsed_s * self.rate).max(0.0)
    }
}

fn pack(t_us: u64, frames: u64) -> u64 {
    ((t_us & TIME_MASK) << FRAME_BITS) | frames.clamp(1, FRAME_MASK)
}

fn unpack(v: u64) -> (u64, u64) {
    (v >> FRAME_BITS, v & FRAME_MASK)
}

/// Streaming 4-point cubic interpolator.
#[derive(Debug, Clone)]
pub struct Interpolator {
    hist: [f32; 4],
    frac: f64,
}

impl Default for Interpolator {
    fn default() -> Self {
        Self::new()
    }
}

impl Interpolator {
    /// A silent interpolator (two samples of delay at unit step).
    pub fn new() -> Self {
        // `frac = 1` makes the first output pull its input sample.
        Self { hist: [0.0; 4], frac: 1.0 }
    }

    /// Produce one output sample, then advance by `step` input samples. `pull` supplies the
    /// next input sample whenever one is needed.
    #[inline]
    pub fn next(&mut self, step: f64, mut pull: impl FnMut() -> f32) -> f32 {
        while self.frac >= 1.0 {
            self.hist = [self.hist[1], self.hist[2], self.hist[3], pull()];
            self.frac -= 1.0;
        }
        let y = catmull_rom(self.hist, self.frac as f32);
        self.frac += step.max(0.0);
        y
    }

    /// Upper bound of the input samples [`Self::next`] pulls while producing `n` outputs.
    ///
    /// Pulls happen before each output, so `n` outputs pull `⌊frac + (n-1)·step⌋` samples; one
    /// more covers rounding in the running phase.
    pub fn max_pulls(&self, n: usize, step: f64) -> usize {
        if n == 0 {
            return 0;
        }
        (self.frac + (n - 1) as f64 * step.max(0.0)).floor() as usize + 1
    }

    /// Back to silence.
    pub fn reset(&mut self) {
        *self = Self::new();
    }
}

#[inline]
fn catmull_rom(y: [f32; 4], t: f32) -> f32 {
    let c1 = 0.5 * (y[2] - y[0]);
    let c2 = y[0] - 2.5 * y[1] + 2.0 * y[2] - 0.5 * y[3];
    let c3 = 0.5 * (y[3] - y[0]) + 1.5 * (y[1] - y[2]);
    ((c3 * t + c2) * t + c1) * t + y[1]
}

/// Converts from a ring filled by an independent clock, compensating clock drift.
#[derive(Debug, Clone)]
pub struct DriftResampler {
    in_rate: f64,
    out_rate: f64,
    nominal: f64,
    target: f64,
    kp: f64,
    ki: f64,
    integ: f64,
    correction: f64,
    fill_avg: f64,
    primed: bool,
    interp: Interpolator,
    underruns: u32,
    overflows: u32,
    arrival: Option<Arc<ArrivalClock>>,
}

impl DriftResampler {
    /// `in_rate` is the ring's (producer) rate, `out_rate` the rate of the samples produced;
    /// `target_fill` is the ring fill (input samples, measured when output is requested) to hold.
    pub fn new(in_rate: u32, out_rate: u32, target_fill: usize) -> Self {
        let in_rate = f64::from(in_rate.max(1));
        let out_rate = f64::from(out_rate.max(1));
        let mut rs = Self {
            in_rate,
            out_rate,
            nominal: in_rate / out_rate,
            target: 1.0,
            kp: 0.0,
            ki: 0.0,
            integ: 0.0,
            correction: 0.0,
            fill_avg: 0.0,
            primed: false,
            interp: Interpolator::new(),
            underruns: 0,
            overflows: 0,
            arrival: None,
        };
        rs.set_target_fill(target_fill);
        rs
    }

    /// Measure the fill net of the producer's undelivered burst (see [`ArrivalClock`]).
    pub fn with_arrival(mut self, clock: Arc<ArrivalClock>) -> Self {
        self.arrival = Some(clock);
        self
    }

    /// Change the fill to hold (e.g. once the real device buffer sizes are known).
    pub fn set_target_fill(&mut self, target_fill: usize) {
        self.target = target_fill.max(1) as f64;
        // Critically damped loop: fill error e = (fill - T) / T obeys de/dt = (R_in / T)(drift - c).
        let w = 1.0 / CONTROL_TAU_S;
        self.kp = 2.0 * w * self.target / self.in_rate;
        self.ki = w * w * self.target / self.in_rate;
    }

    /// Fill being held, input samples.
    pub fn target_fill(&self) -> usize {
        self.target as usize
    }

    /// Ring fill (net of the producer's pending burst) above which samples are discarded.
    pub fn high_water(&self, out_len: usize) -> usize {
        (2.0 * self.target + 2.0 * self.nominal * out_len as f64) as usize + 64
    }

    /// Current relative speed correction (positive = consuming faster than nominal).
    pub fn correction(&self) -> f64 {
        self.correction
    }

    /// Smoothed ring fill, input samples.
    pub fn smoothed_fill(&self) -> f64 {
        self.fill_avg
    }

    /// The ring reached its target fill and audio is flowing.
    pub fn is_primed(&self) -> bool {
        self.primed
    }

    /// Times the ring ran dry while playing.
    pub fn underruns(&self) -> u32 {
        self.underruns
    }

    /// Times the ring overflowed its high-water mark (samples discarded).
    pub fn overflows(&self) -> u32 {
        self.overflows
    }

    /// Glitches of either kind.
    pub fn xruns(&self) -> u32 {
        self.underruns.wrapping_add(self.overflows)
    }

    /// Fill `out` from `ring`. Returns `false` when silence was produced (priming or underrun).
    pub fn process(&mut self, ring: &mut Consumer<f32>, out: &mut [f32]) -> bool {
        let pending = self.arrival.as_ref().map_or(0.0, |c| c.pending());
        self.process_with_pending(ring, out, pending)
    }

    /// [`DriftResampler::process`] with an explicit count of samples the producer's last burst
    /// delivered ahead of a continuous stream (see [`ArrivalClock::pending`]).
    pub fn process_with_pending(&mut self, ring: &mut Consumer<f32>, out: &mut [f32], pending: f64) -> bool {
        let n = out.len();
        if n == 0 {
            return self.primed;
        }
        let mut avail = ring.slots();
        let pending = if pending.is_finite() { pending.clamp(0.0, avail as f64) } else { 0.0 };
        if avail > self.high_water(n) + pending as usize {
            let keep = (self.target + pending) as usize;
            let excess = avail.saturating_sub(keep);
            if let Ok(chunk) = ring.read_chunk(excess) {
                chunk.commit_all();
            }
            avail -= excess;
            self.overflows = self.overflows.wrapping_add(1);
            self.fill_avg = (avail as f64 - pending).max(0.0);
        }
        // Fill a continuous stream would show right now.
        let fill = (avail as f64 - pending).max(0.0);
        if !self.primed {
            if fill < self.target {
                out.fill(0.0);
                return false;
            }
            self.primed = true;
            self.fill_avg = fill;
        }

        let dt = n as f64 / self.out_rate;
        let a = 1.0 - (-dt / FILL_SMOOTH_S).exp();
        self.fill_avg += a * (fill - self.fill_avg);
        let e = (self.fill_avg - self.target) / self.target;
        self.integ = (self.integ + self.ki * e * dt).clamp(-MAX_CORRECTION, MAX_CORRECTION);
        self.correction = (self.kp * e + self.integ).clamp(-MAX_CORRECTION, MAX_CORRECTION);
        let step = self.nominal * (1.0 + self.correction);

        let need = self.interp.max_pulls(n, step);
        if avail < need {
            out.fill(0.0);
            self.primed = false;
            self.underruns = self.underruns.wrapping_add(1);
            return false;
        }
        let Ok(chunk) = ring.read_chunk(need) else {
            out.fill(0.0);
            return false;
        };
        let (first, second) = chunk.as_slices();
        let mut input = first.iter().chain(second.iter()).copied();
        let mut used = 0usize;
        for o in out.iter_mut() {
            *o = self.interp.next(step, || {
                used += 1;
                input.next().unwrap_or(0.0)
            });
        }
        chunk.commit(used.min(need));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_step_is_a_pure_delay() {
        let input: Vec<f32> = (0..64).map(|i| (i as f32 * 0.37).sin()).collect();
        let mut it = input.iter().copied();
        let mut interp = Interpolator::new();
        let out: Vec<f32> = (0..64).map(|_| interp.next(1.0, || it.next().unwrap_or(0.0))).collect();
        for i in 3..64 {
            assert!((out[i] - input[i - 2]).abs() < 1e-6, "sample {i}");
        }
    }

    #[test]
    fn half_step_interpolates_lines_exactly() {
        let mut k = 0.0f32;
        let mut interp = Interpolator::new();
        let out: Vec<f32> = (0..40)
            .map(|_| {
                interp.next(0.5, || {
                    k += 1.0;
                    k
                })
            })
            .collect();
        for w in out[8..].windows(2) {
            assert!((w[1] - w[0] - 0.5).abs() < 1e-5);
        }
    }

    #[test]
    fn max_pulls_is_an_upper_bound() {
        let mut interp = Interpolator::new();
        for &step in &[0.5, 0.91875, 1.0, 1.0884, 4.0] {
            for n in [1usize, 7, 480] {
                let bound = interp.max_pulls(n, step);
                let mut pulled = 0;
                for _ in 0..n {
                    interp.next(step, || {
                        pulled += 1;
                        0.0
                    });
                }
                assert!(pulled <= bound, "step {step} n {n}: {pulled} > {bound}");
            }
        }
    }

    struct SimResult {
        underruns: u32,
        overflows: u32,
        min_fill: usize,
        max_fill: usize,
        final_correction: f64,
        target: usize,
    }

    /// Producer (device clock at `in_rate·(1+drift)`) pushes 10 ms bursts and stamps them on an
    /// [`ArrivalClock`]; the consumer pulls 480 samples every 10 ms of the master clock.
    fn simulate(in_rate: u32, drift: f64, seconds: f64) -> SimResult {
        let out_rate = 48_000u32;
        let burst = (in_rate / 100) as usize;
        let n_out = 480usize;
        let nominal = f64::from(in_rate) / f64::from(out_rate);
        // As `io::capture_target`: one consumer pull, half a producer burst of jitter margin and
        // 2 ms (the clock removes the producer's burst sawtooth, so no whole burst is needed).
        let target = (n_out as f64 * nominal).ceil() as usize + burst / 2 + in_rate as usize / 500;
        let clock = ArrivalClock::new(in_rate);
        let us = |t: f64| (t * 1e6) as u64;
        let (mut tx, mut rx) = rtrb::RingBuffer::<f32>::new(16_384);
        let mut rs = DriftResampler::new(in_rate, out_rate, target);
        let producer_period = burst as f64 / (f64::from(in_rate) * (1.0 + drift));
        let consumer_period = n_out as f64 / f64::from(out_rate);
        let (mut t_p, mut t_c) = (0.0, consumer_period * 0.37);
        let mut out = vec![0.0f32; n_out];
        let mut phase = 0.0f32;
        let (mut min_fill, mut max_fill) = (usize::MAX, 0);
        let mut underruns_after_prime = 0;
        let mut was_primed = false;
        while t_c < seconds {
            if t_p <= t_c {
                for _ in 0..burst {
                    phase += 0.01;
                    let _ = tx.push(phase.sin());
                }
                clock.note_push_at(burst, us(t_p));
                t_p += producer_period;
            } else {
                let before = rs.underruns();
                let fill = rx.slots();
                rs.process_with_pending(&mut rx, &mut out, clock.pending_at(us(t_c)));
                if was_primed {
                    underruns_after_prime += rs.underruns() - before;
                    if t_c > 2.0 {
                        min_fill = min_fill.min(fill);
                        max_fill = max_fill.max(fill);
                    }
                }
                was_primed |= rs.is_primed();
                assert!(out.iter().all(|x| x.is_finite()));
                t_c += consumer_period;
            }
        }
        SimResult {
            underruns: underruns_after_prime,
            overflows: rs.overflows(),
            min_fill,
            max_fill,
            final_correction: rs.correction(),
            target,
        }
    }

    fn check(in_rate: u32, drift: f64) {
        let r = simulate(in_rate, drift, 60.0);
        assert_eq!(r.underruns, 0, "{in_rate} Hz drift {drift}: underruns");
        assert_eq!(r.overflows, 0, "{in_rate} Hz drift {drift}: overflows");
        // Raw fill seen by the consumer: the target plus up to one producer burst.
        let burst = (in_rate / 100) as usize;
        let (lo, hi) = (r.target / 2, r.target * 2 + burst);
        assert!(r.min_fill >= lo && r.max_fill <= hi, "{in_rate} Hz drift {drift}: fill {}..{} target {}", r.min_fill, r.max_fill, r.target);
        assert!((r.final_correction - drift).abs() < 5e-4, "{in_rate} Hz drift {drift}: correction {}", r.final_correction);
    }

    #[test]
    fn holds_fill_under_positive_drift() {
        check(48_000, 0.003);
    }

    #[test]
    fn holds_fill_under_negative_drift() {
        check(48_000, -0.003);
    }

    #[test]
    fn holds_fill_across_rates_with_drift() {
        check(44_100, 0.003);
        check(44_100, -0.003);
        check(96_000, 0.002);
    }

    #[test]
    fn underrun_outputs_silence_and_reprimes() {
        let (mut tx, mut rx) = rtrb::RingBuffer::<f32>::new(4096);
        let mut rs = DriftResampler::new(48_000, 48_000, 960);
        let mut out = vec![1.0f32; 480];
        assert!(!rs.process(&mut rx, &mut out));
        assert!(out.iter().all(|&x| x == 0.0));
        for _ in 0..960 {
            tx.push(0.5).expect("ring has room");
        }
        assert!(rs.process(&mut rx, &mut out));
        assert!(rs.process(&mut rx, &mut out));
        assert!(!rs.process(&mut rx, &mut out), "ring ran dry");
        assert_eq!(rs.underruns(), 1);
        assert!(!rs.is_primed());
    }

    #[test]
    fn overflow_discards_down_to_target() {
        let (mut tx, mut rx) = rtrb::RingBuffer::<f32>::new(16_384);
        let mut rs = DriftResampler::new(48_000, 48_000, 960);
        for _ in 0..10_000 {
            tx.push(0.1).expect("ring has room");
        }
        let mut out = vec![0.0f32; 480];
        assert!(rs.process(&mut rx, &mut out));
        assert_eq!(rs.overflows(), 1);
        assert!(rx.slots() < 960);
    }

    #[test]
    fn arrival_clock_tracks_the_undelivered_part_of_a_burst() {
        let clock = ArrivalClock::new(48_000);
        assert_eq!(clock.pending_at(5_000), 0.0, "nothing pushed yet");
        clock.note_push_at(480, 1_000_000);
        assert_eq!(clock.pending_at(1_000_000), 480.0);
        assert!((clock.pending_at(1_005_000) - 240.0).abs() < 1e-6);
        assert_eq!(clock.pending_at(1_020_000), 0.0, "late producer owes nothing");
        // Blocks written back to back in one callback form one burst.
        clock.note_push_at(480, 2_000_000);
        clock.note_push_at(480, 2_000_100);
        clock.note_push_at(480, 2_000_200);
        assert!((clock.pending_at(2_000_200) - 1_440.0).abs() < 1e-6);
        // The next callback starts a new burst.
        clock.note_push_at(480, 2_030_000);
        assert_eq!(clock.pending_at(2_030_000), 480.0);
        clock.note_push_at(0, 2_031_000);
        assert_eq!(clock.pending_at(2_030_000), 480.0, "empty pushes are ignored");
    }

    #[test]
    fn arrival_clock_survives_timestamp_wrap() {
        let clock = ArrivalClock::new(48_000);
        // 1 ms before the wrap; 5 ms later the timestamp reads 4 ms.
        clock.note_push_at(480, TIME_MASK + 1 - 1_000);
        assert!((clock.pending_at(4_000) - 240.0).abs() < 1e-6);
    }

    #[test]
    fn pending_burst_is_not_mistaken_for_overflow_or_fill() {
        let (mut tx, mut rx) = rtrb::RingBuffer::<f32>::new(16_384);
        let mut rs = DriftResampler::new(48_000, 48_000, 960);
        for _ in 0..(960 + 4_800) {
            tx.push(0.1).expect("ring has room");
        }
        let mut out = vec![0.0f32; 480];
        // A 100 ms burst just landed: the fill net of it is the target, nothing is discarded.
        assert!(rs.process_with_pending(&mut rx, &mut out, 4_800.0));
        assert_eq!(rs.overflows(), 0);
        assert!((rs.smoothed_fill() - 960.0).abs() < 1.0);
        assert!(rs.correction().abs() < 1e-9);
        // Priming waits for the net fill.
        let (mut tx, mut rx) = rtrb::RingBuffer::<f32>::new(4_096);
        let mut rs = DriftResampler::new(48_000, 48_000, 960);
        for _ in 0..1_000 {
            tx.push(0.1).expect("ring has room");
        }
        assert!(!rs.process_with_pending(&mut rx, &mut out, 480.0));
        assert!(rs.process_with_pending(&mut rx, &mut out, 0.0));
    }
}
