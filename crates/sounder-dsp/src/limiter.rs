//! Always-on lookahead peak limiter on the virtual-mic output (PRD §11.3: protects teammates' ears).

/// Brick-wall lookahead limiter. Never lets a sample exceed the ceiling.
pub struct Limiter {
    ceiling: f32,
    sample_rate: u32,
    reduction_db: f32,
}

impl Limiter {
    /// `ceiling_db` in dBFS (e.g. -1.0). Lookahead is ~1.5 ms.
    pub fn new(sample_rate: u32, ceiling_db: f32) -> Self {
        Self { ceiling: crate::util::db_to_gain(ceiling_db), sample_rate, reduction_db: 0.0 }
    }

    pub fn set_ceiling_db(&mut self, ceiling_db: f32) {
        self.ceiling = crate::util::db_to_gain(ceiling_db);
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        // STUB: hard clip. Implementer replaces with lookahead gain computer + smoothing.
        let c = self.ceiling;
        for x in buf.iter_mut() {
            *x = crate::util::sanitize(*x).clamp(-c, c);
        }
    }

    /// Current gain reduction in dB (>= 0).
    pub fn reduction_db(&self) -> f32 {
        self.reduction_db
    }

    pub fn latency_samples(&self) -> usize {
        let _ = self.sample_rate;
        0
    }

    pub fn reset(&mut self) {
        self.reduction_db = 0.0;
    }
}
