//! A clock for when no output device is open (headless mode, or no outputs at all): runs
//! engine blocks on a timer thread so metering, events and clip lifetimes keep working.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::health::StreamHealth;
use super::source::BlockSource;

/// Runs `BlockSource` blocks in real time on its own thread until dropped.
pub(crate) struct TimerDriver {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl TimerDriver {
    /// Start a driver producing one `block`-sample block per `block / sample_rate` seconds.
    pub(crate) fn start(mut src: BlockSource, block: usize, sample_rate: u32, health: Arc<StreamHealth>) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let period = Duration::from_secs_f64(block.max(1) as f64 / f64::from(sample_rate.max(1)));
        let join = std::thread::Builder::new().name("sounder-null-driver".into()).spawn(move || {
            let _boost = sounder_platform::thread::boost_current_thread_pro_audio();
            let mut deadline = Instant::now();
            while !stop_flag.load(Ordering::Acquire) {
                health.beat();
                src.run_block();
                deadline += period;
                let now = Instant::now();
                if deadline > now {
                    std::thread::sleep(deadline - now);
                } else if now - deadline > period * 10 {
                    // Fell far behind (system suspend?): resynchronise instead of bursting.
                    deadline = now;
                }
            }
        })?;
        Ok(Self { stop, join: Some(join) })
    }
}

impl Drop for TimerDriver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}
