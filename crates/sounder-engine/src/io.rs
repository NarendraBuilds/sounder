//! Device I/O: cpal streams, the block pump driven by the master clock, the timer driver used
//! when no output device is open, and per-stream health tracking.
//!
//! ```text
//! capture cb ──► ring ──► DriftResampler ─┐
//!                                         ├─► BlockSource (master cb / timer) ─► virtual mic
//!                                         │          └─► monitor ring ──► DriftResampler ─► monitor cb
//! ```

mod health;
mod source;
mod streams;
mod timer;

pub(crate) use health::{E_STALLED, StreamHealth};
pub(crate) use source::{Attach, AttachPort, BlockSource, CaptureTap, Role};
pub(crate) use streams::{
    OpenedStream, capture_target, master_burst, monitor_target, open_capture, open_master, open_monitor,
};
pub(crate) use timer::TimerDriver;
