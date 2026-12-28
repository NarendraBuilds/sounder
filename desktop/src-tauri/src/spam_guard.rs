//! Clip rate limiting (PRD §11.3): a minimum interval between clip starts and a per-minute cap.
//!
//! The guard is shared by every trigger (UI, hotkeys, deck); panic/stop are never limited and
//! monitor-only previews never pass through it.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use sounder_model::SpamGuard;

const MINUTE: Duration = Duration::from_secs(60);

/// Sliding-window admission state.
#[derive(Debug, Default)]
pub struct SpamGuardState {
    /// Admitted starts within the last minute, oldest first.
    history: VecDeque<Instant>,
}

impl SpamGuardState {
    /// Create an empty guard.
    pub fn new() -> Self {
        Self::default()
    }

    /// Try to admit a clip start at `now`. On success the start is recorded and its timestamp
    /// returned (pass it to [`SpamGuardState::refund`] if the clip then fails to play).
    /// On refusal returns how long to wait, in ms (always ≥ 1).
    pub fn try_admit(&mut self, cfg: &SpamGuard, now: Instant) -> Result<Instant, u32> {
        while let Some(front) = self.history.front() {
            if now.saturating_duration_since(*front) >= MINUTE {
                self.history.pop_front();
            } else {
                break;
            }
        }
        if !cfg.enabled {
            return Ok(now);
        }
        let mut wait = Duration::ZERO;
        if cfg.min_interval_ms > 0
            && let Some(last) = self.history.back()
        {
            let min = Duration::from_millis(u64::from(cfg.min_interval_ms));
            let since = now.saturating_duration_since(*last);
            if since < min {
                wait = wait.max(min - since);
            }
        }
        let cap = cfg.max_per_minute as usize;
        if cap > 0 && self.history.len() >= cap {
            // The oldest start that must drop out of the window before another one fits.
            let idx = self.history.len() - cap;
            if let Some(oldest) = self.history.get(idx) {
                let leaves_at = *oldest + MINUTE;
                wait = wait.max(leaves_at.saturating_duration_since(now));
            }
        }
        if wait > Duration::ZERO {
            let ms = wait.as_millis().clamp(1, u128::from(u32::MAX)) as u32;
            return Err(ms);
        }
        self.history.push_back(now);
        Ok(now)
    }

    /// Forget an admission (the clip did not actually start).
    pub fn refund(&mut self, at: Instant) {
        if let Some(pos) = self.history.iter().rposition(|t| *t == at) {
            self.history.remove(pos);
        }
    }

    /// Number of starts recorded within the window.
    pub fn recent(&self) -> usize {
        self.history.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(min: u32, per_min: u32) -> SpamGuard {
        SpamGuard { enabled: true, min_interval_ms: min, max_per_minute: per_min }
    }

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    #[test]
    fn min_interval_refuses_with_remaining_time() {
        let t0 = Instant::now();
        let mut g = SpamGuardState::new();
        let c = cfg(2000, 0);
        assert!(g.try_admit(&c, t0).is_ok());
        assert_eq!(g.try_admit(&c, t0 + ms(500)), Err(1500));
        assert!(g.try_admit(&c, t0 + ms(2000)).is_ok());
    }

    #[test]
    fn refusals_are_not_recorded() {
        let t0 = Instant::now();
        let mut g = SpamGuardState::new();
        let c = cfg(1000, 0);
        g.try_admit(&c, t0).unwrap_or(t0);
        for i in 1..10 {
            assert!(g.try_admit(&c, t0 + ms(i * 50)).is_err());
        }
        assert_eq!(g.recent(), 1);
        assert!(g.try_admit(&c, t0 + ms(1000)).is_ok());
    }

    #[test]
    fn per_minute_cap() {
        let t0 = Instant::now();
        let mut g = SpamGuardState::new();
        let c = cfg(0, 3);
        for i in 0..3 {
            assert!(g.try_admit(&c, t0 + ms(i * 1000)).is_ok());
        }
        // Fourth start must wait until the first leaves the window (t0 + 60 s).
        assert_eq!(g.try_admit(&c, t0 + ms(10_000)), Err(50_000));
        assert!(g.try_admit(&c, t0 + ms(60_000)).is_ok());
        assert_eq!(g.recent(), 3);
    }

    #[test]
    fn both_limits_take_the_longer_wait() {
        let t0 = Instant::now();
        let mut g = SpamGuardState::new();
        let c = cfg(5000, 1);
        assert!(g.try_admit(&c, t0).is_ok());
        assert_eq!(g.try_admit(&c, t0 + ms(1000)), Err(59_000));
    }

    #[test]
    fn disabled_or_zero_limits_admit_everything() {
        let t0 = Instant::now();
        let mut g = SpamGuardState::new();
        let off = SpamGuard { enabled: false, min_interval_ms: 2000, max_per_minute: 1 };
        for i in 0..20 {
            assert!(g.try_admit(&off, t0 + ms(i)).is_ok());
        }
        let zero = cfg(0, 0);
        for i in 0..20 {
            assert!(g.try_admit(&zero, t0 + ms(100 + i)).is_ok());
        }
    }

    #[test]
    fn refund_restores_capacity() {
        let t0 = Instant::now();
        let mut g = SpamGuardState::new();
        let c = cfg(2000, 10);
        let at = g.try_admit(&c, t0).unwrap_or(t0);
        g.refund(at);
        assert_eq!(g.recent(), 0);
        assert!(g.try_admit(&c, t0 + ms(10)).is_ok());
    }

    #[test]
    fn retry_is_at_least_one_ms() {
        let t0 = Instant::now();
        let mut g = SpamGuardState::new();
        let c = cfg(1, 0);
        assert!(g.try_admit(&c, t0).is_ok());
        assert_eq!(g.try_admit(&c, t0), Err(1));
    }
}
