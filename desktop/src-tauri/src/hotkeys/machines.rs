//! Pure state machines for the advanced triggers (PRD §6.5): double-tap and two-key chords.
//!
//! Both are driven by key *press* events with an injected clock so they can be unit tested
//! without an OS or a runtime.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Detects two presses of the same binding within its time window.
#[derive(Debug, Default)]
pub struct DoubleTap {
    last: HashMap<usize, Instant>,
}

impl DoubleTap {
    /// Create an idle detector.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed a press of binding `id`. Returns `true` when this press completes a double tap
    /// (the detector then resets for that binding, so a third tap starts a new sequence).
    pub fn press(&mut self, id: usize, window: Duration, now: Instant) -> bool {
        match self.last.get(&id) {
            Some(prev) if now.saturating_duration_since(*prev) <= window => {
                self.last.remove(&id);
                true
            }
            _ => {
                self.last.insert(id, now);
                false
            }
        }
    }

    /// Forget all pending first taps.
    pub fn reset(&mut self) {
        self.last.clear();
    }
}

/// One chord definition: press `leader`, then `key` within `timeout`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChordDef {
    /// Canonical leader accelerator.
    pub leader: String,
    /// Canonical second accelerator.
    pub key: String,
    /// How long after the leader the second key is accepted.
    pub timeout: Duration,
}

/// What a press did to the chord machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChordPress {
    /// Not chord related; the machine was idle and stays idle.
    Pass,
    /// The machine was armed but this press cancelled it (process the press normally).
    Disarmed,
    /// A leader was pressed: listen for `keys` until `deadline`.
    Armed {
        /// Distinct second keys of every chord with this leader.
        keys: Vec<String>,
        /// Latest deadline among those chords.
        deadline: Instant,
        /// Identifies this arming (for timeout events).
        generation: u64,
    },
    /// The chord at this index in the definitions completed. The press is consumed.
    Fire(usize),
}

#[derive(Debug, Clone)]
struct ArmedState {
    leader: String,
    at: Instant,
    generation: u64,
}

/// Two-key chord recognizer.
#[derive(Debug, Default)]
pub struct ChordMachine {
    armed: Option<ArmedState>,
    generation: u64,
}

impl ChordMachine {
    /// Create an idle machine.
    pub fn new() -> Self {
        Self::default()
    }

    /// True while waiting for a second key.
    pub fn is_armed(&self) -> bool {
        self.armed.is_some()
    }

    /// Feed a key press (canonical accelerator) at `now`.
    pub fn press(&mut self, accel: &str, now: Instant, defs: &[ChordDef]) -> ChordPress {
        let mut was_armed = false;
        if let Some(armed) = self.armed.take() {
            was_armed = true;
            let elapsed = now.saturating_duration_since(armed.at);
            if let Some(i) =
                defs.iter().position(|d| d.leader == armed.leader && d.key == accel && elapsed <= d.timeout)
            {
                return ChordPress::Fire(i);
            }
        }
        let mut keys: Vec<String> = Vec::new();
        let mut longest = Duration::ZERO;
        for d in defs.iter().filter(|d| d.leader == accel) {
            if !keys.contains(&d.key) {
                keys.push(d.key.clone());
            }
            longest = longest.max(d.timeout);
        }
        if !keys.is_empty() {
            self.generation = self.generation.wrapping_add(1);
            self.armed = Some(ArmedState { leader: accel.to_string(), at: now, generation: self.generation });
            return ChordPress::Armed { keys, deadline: now + longest, generation: self.generation };
        }
        if was_armed { ChordPress::Disarmed } else { ChordPress::Pass }
    }

    /// A timeout scheduled for `generation` elapsed. Returns `true` if that arming was still
    /// active and is now cancelled.
    pub fn timeout(&mut self, generation: u64) -> bool {
        match &self.armed {
            Some(a) if a.generation == generation => {
                self.armed = None;
                true
            }
            _ => false,
        }
    }

    /// Cancel any pending chord. Returns `true` if one was armed.
    pub fn disarm(&mut self) -> bool {
        self.armed.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    #[test]
    fn double_tap_within_window_fires_once() {
        let t0 = Instant::now();
        let mut d = DoubleTap::new();
        assert!(!d.press(0, ms(300), t0));
        assert!(d.press(0, ms(300), t0 + ms(200)));
        // Third tap starts a new sequence.
        assert!(!d.press(0, ms(300), t0 + ms(300)));
        assert!(d.press(0, ms(300), t0 + ms(500)));
    }

    #[test]
    fn double_tap_too_slow_restarts() {
        let t0 = Instant::now();
        let mut d = DoubleTap::new();
        assert!(!d.press(1, ms(250), t0));
        assert!(!d.press(1, ms(250), t0 + ms(400)));
        assert!(d.press(1, ms(250), t0 + ms(600)));
    }

    #[test]
    fn double_tap_bindings_are_independent() {
        let t0 = Instant::now();
        let mut d = DoubleTap::new();
        assert!(!d.press(1, ms(300), t0));
        assert!(!d.press(2, ms(300), t0 + ms(50)));
        assert!(d.press(1, ms(300), t0 + ms(100)));
        assert!(d.press(2, ms(300), t0 + ms(150)));
        d.reset();
        assert!(!d.press(1, ms(300), t0 + ms(200)));
    }

    fn defs() -> Vec<ChordDef> {
        vec![
            ChordDef { leader: "Control+K".into(), key: "1".into(), timeout: ms(1000) },
            ChordDef { leader: "Control+K".into(), key: "2".into(), timeout: ms(500) },
            ChordDef { leader: "Control+J".into(), key: "1".into(), timeout: ms(800) },
        ]
    }

    #[test]
    fn chord_arms_and_fires() {
        let t0 = Instant::now();
        let mut m = ChordMachine::new();
        let d = defs();
        match m.press("Control+K", t0, &d) {
            ChordPress::Armed { keys, deadline, .. } => {
                assert_eq!(keys, vec!["1".to_string(), "2".to_string()]);
                assert_eq!(deadline, t0 + ms(1000));
            }
            other => panic!("expected armed, got {other:?}"),
        }
        assert!(m.is_armed());
        assert_eq!(m.press("2", t0 + ms(300), &d), ChordPress::Fire(1));
        assert!(!m.is_armed());
        assert_eq!(m.press("2", t0 + ms(350), &d), ChordPress::Pass);
    }

    #[test]
    fn chord_per_definition_timeout() {
        let t0 = Instant::now();
        let mut m = ChordMachine::new();
        let d = defs();
        m.press("Control+K", t0, &d);
        // "2" only has 500 ms: too late -> disarmed, press passes through.
        assert_eq!(m.press("2", t0 + ms(600), &d), ChordPress::Disarmed);
        m.press("Control+K", t0 + ms(700), &d);
        // "1" has 1000 ms.
        assert_eq!(m.press("1", t0 + ms(1600), &d), ChordPress::Fire(0));
    }

    #[test]
    fn chord_other_key_disarms_and_new_leader_rearms() {
        let t0 = Instant::now();
        let mut m = ChordMachine::new();
        let d = defs();
        m.press("Control+K", t0, &d);
        assert_eq!(m.press("F5", t0 + ms(10), &d), ChordPress::Disarmed);
        assert!(!m.is_armed());
        m.press("Control+K", t0 + ms(20), &d);
        // Switching leader re-arms for the new leader.
        assert!(matches!(m.press("Control+J", t0 + ms(30), &d), ChordPress::Armed { .. }));
        assert_eq!(m.press("1", t0 + ms(40), &d), ChordPress::Fire(2));
    }

    #[test]
    fn chord_leader_repress_rearms_with_new_generation() {
        let t0 = Instant::now();
        let mut m = ChordMachine::new();
        let d = defs();
        let g1 = match m.press("Control+K", t0, &d) {
            ChordPress::Armed { generation, .. } => generation,
            other => panic!("{other:?}"),
        };
        let g2 = match m.press("Control+K", t0 + ms(900), &d) {
            ChordPress::Armed { generation, .. } => generation,
            other => panic!("{other:?}"),
        };
        assert_ne!(g1, g2);
        // The stale timeout must not cancel the fresh arming.
        assert!(!m.timeout(g1));
        assert!(m.is_armed());
        assert_eq!(m.press("1", t0 + ms(1800), &d), ChordPress::Fire(0));
    }

    #[test]
    fn chord_timeout_and_disarm() {
        let t0 = Instant::now();
        let mut m = ChordMachine::new();
        let d = defs();
        let g = match m.press("Control+K", t0, &d) {
            ChordPress::Armed { generation, .. } => generation,
            other => panic!("{other:?}"),
        };
        assert!(m.timeout(g));
        assert!(!m.timeout(g));
        assert_eq!(m.press("1", t0 + ms(10), &d), ChordPress::Pass);
        m.press("Control+K", t0, &d);
        assert!(m.disarm());
        assert!(!m.disarm());
    }

    #[test]
    fn chord_same_key_as_leader() {
        let t0 = Instant::now();
        let d = vec![ChordDef { leader: "Control+K".into(), key: "Control+K".into(), timeout: ms(400) }];
        let mut m = ChordMachine::new();
        assert!(matches!(m.press("Control+K", t0, &d), ChordPress::Armed { .. }));
        assert_eq!(m.press("Control+K", t0 + ms(100), &d), ChordPress::Fire(0));
    }
}
