//! Real-time-safe exits from the audio thread: events to the worker and objects to drop elsewhere.

use std::sync::Arc;

use sounder_dsp::VoiceChain;
use sounder_model::PlaybackState;

/// Something the graph reports to the control side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GraphEvent {
    /// A voice changed state (Queued / Playing / Stopped) or reported progress (Playing).
    Voice {
        /// Engine voice id given in [`super::VoiceStart::voice_id`].
        voice_id: u64,
        /// New state; progress updates repeat `Playing`.
        state: PlaybackState,
        /// Playback position, ms.
        pos_ms: u32,
        /// Clip duration, ms.
        dur_ms: u32,
    },
    /// At least one `Mixed` voice is (or no longer is) sounding.
    ClipsActive(bool),
}

/// An object the audio thread is done with. Dropping it may free memory, so it is handed to a
/// non-real-time thread through the garbage ring instead.
pub enum Garbage {
    /// A replaced or rejected voice chain.
    Chain(Box<VoiceChain>),
    /// The sample buffer of a finished, stolen or rejected voice.
    Samples(Arc<[f32]>),
}

impl std::fmt::Debug for Garbage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Garbage::Chain(_) => f.write_str("Garbage::Chain"),
            Garbage::Samples(s) => write!(f, "Garbage::Samples({})", s.len()),
        }
    }
}

/// Ring capacities. Generous so a stalled worker (a few seconds) loses nothing.
pub(crate) const EVENT_RING: usize = 4096;
pub(crate) const GARBAGE_RING: usize = 1024;
const EVENT_BACKLOG: usize = 256;
const GARBAGE_BACKLOG: usize = 128;

/// Producer side of the event and garbage rings plus small preallocated backlogs used when a
/// ring is momentarily full. Never allocates after construction.
pub(crate) struct Outbox {
    events: rtrb::Producer<GraphEvent>,
    event_backlog: Vec<GraphEvent>,
    garbage: rtrb::Producer<Garbage>,
    garbage_backlog: Vec<Garbage>,
}

impl Outbox {
    pub(crate) fn new() -> (Self, rtrb::Consumer<GraphEvent>, rtrb::Consumer<Garbage>) {
        let (events, events_rx) = rtrb::RingBuffer::new(EVENT_RING);
        let (garbage, garbage_rx) = rtrb::RingBuffer::new(GARBAGE_RING);
        let outbox = Self {
            events,
            event_backlog: Vec::with_capacity(EVENT_BACKLOG),
            garbage,
            garbage_backlog: Vec::with_capacity(GARBAGE_BACKLOG),
        };
        (outbox, events_rx, garbage_rx)
    }

    /// Retry anything parked in the backlogs (call once per block).
    pub(crate) fn flush(&mut self) {
        while let Some(&ev) = self.event_backlog.first() {
            if self.events.push(ev).is_err() {
                break;
            }
            self.event_backlog.remove(0);
        }
        while let Some(g) = self.garbage_backlog.pop() {
            if let Err(rtrb::PushError::Full(g)) = self.garbage.push(g) {
                self.garbage_backlog.push(g);
                break;
            }
        }
    }

    /// Report an event. State changes (`important`) are parked if the ring is full; progress
    /// updates are simply dropped.
    pub(crate) fn event(&mut self, ev: GraphEvent, important: bool) {
        if !self.event_backlog.is_empty() {
            self.flush();
        }
        if self.event_backlog.is_empty() && self.events.push(ev).is_ok() {
            return;
        }
        if important && self.event_backlog.len() < self.event_backlog.capacity() {
            self.event_backlog.push(ev);
        }
    }

    /// Hand an object to the worker for dropping.
    pub(crate) fn trash(&mut self, g: Garbage) {
        match self.garbage.push(g) {
            Ok(()) => {}
            Err(rtrb::PushError::Full(g)) => {
                if self.garbage_backlog.len() < self.garbage_backlog.capacity() {
                    self.garbage_backlog.push(g);
                } else {
                    // Last resort: leaking is better than freeing on the audio thread.
                    std::mem::forget(g);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backlog_preserves_order_and_capacity() {
        let (mut out, mut rx, _g) = Outbox::new();
        for i in 0..(EVENT_RING + 10) as u64 {
            out.event(GraphEvent::Voice { voice_id: i, state: PlaybackState::Stopped, pos_ms: 0, dur_ms: 0 }, true);
        }
        let cap = out.event_backlog.capacity();
        let mut seen = Vec::new();
        while let Ok(GraphEvent::Voice { voice_id, .. }) = rx.pop() {
            seen.push(voice_id);
        }
        out.flush();
        while let Ok(GraphEvent::Voice { voice_id, .. }) = rx.pop() {
            seen.push(voice_id);
        }
        assert_eq!(seen.len(), EVENT_RING + 10);
        assert!(seen.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(out.event_backlog.capacity(), cap, "backlog must not reallocate");
    }

    #[test]
    fn garbage_overflow_is_parked_then_flushed() {
        let (mut out, _rx, mut grx) = Outbox::new();
        let samples: Arc<[f32]> = Arc::from(vec![0.0f32; 4]);
        for _ in 0..GARBAGE_RING + 5 {
            out.trash(Garbage::Samples(samples.clone()));
        }
        assert_eq!(out.garbage_backlog.len(), 5);
        let mut n = 0;
        while grx.pop().is_ok() {
            n += 1;
        }
        out.flush();
        while grx.pop().is_ok() {
            n += 1;
        }
        assert_eq!(n, GARBAGE_RING + 5);
        assert_eq!(Arc::strong_count(&samples), 1);
    }
}
