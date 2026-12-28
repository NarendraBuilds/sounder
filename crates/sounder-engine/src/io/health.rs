//! Per-stream health flags written by audio callbacks / error callbacks and read by the worker.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use cpal::ErrorKind;

/// How the engine reacts to a stream error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorClass {
    /// Informational (e.g. the OS rerouted a default-device stream).
    Ignore,
    /// A glitch: count it.
    Xrun,
    /// The stream is dead: restart.
    Fatal(u8),
}

const E_DISCONNECTED: u8 = 1;
const E_BUSY: u8 = 2;
const E_INVALIDATED: u8 = 3;
const E_PERMISSION: u8 = 4;
const E_BACKEND: u8 = 5;
const E_OTHER: u8 = 6;
/// The callback stopped arriving (set by the worker's watchdog).
pub(crate) const E_STALLED: u8 = 7;

/// Map a cpal error kind to the engine's reaction.
pub(crate) fn classify(kind: ErrorKind) -> ErrorClass {
    match kind {
        ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => ErrorClass::Ignore,
        ErrorKind::Xrun => ErrorClass::Xrun,
        ErrorKind::DeviceNotAvailable => ErrorClass::Fatal(E_DISCONNECTED),
        ErrorKind::DeviceBusy => ErrorClass::Fatal(E_BUSY),
        ErrorKind::StreamInvalidated | ErrorKind::UnsupportedConfig => ErrorClass::Fatal(E_INVALIDATED),
        ErrorKind::PermissionDenied => ErrorClass::Fatal(E_PERMISSION),
        ErrorKind::BackendError | ErrorKind::ResourceExhausted | ErrorKind::HostUnavailable => ErrorClass::Fatal(E_BACKEND),
        _ => ErrorClass::Fatal(E_OTHER),
    }
}

/// Human-readable failure reason.
pub(crate) fn describe(code: u8) -> &'static str {
    match code {
        E_DISCONNECTED => "device disconnected",
        E_BUSY => "device busy (in use by another application?)",
        E_INVALIDATED => "device format changed",
        E_PERMISSION => "permission denied (check microphone privacy settings)",
        E_BACKEND => "audio backend error",
        E_STALLED => "device stopped delivering audio",
        _ => "stream error",
    }
}

/// Lock-free health record of one stream.
#[derive(Debug, Default)]
pub(crate) struct StreamHealth {
    failed: AtomicBool,
    code: AtomicU8,
    xruns: AtomicU32,
    callbacks: AtomicU64,
}

impl StreamHealth {
    /// Count one callback (heartbeat).
    #[inline]
    pub(crate) fn beat(&self) {
        self.callbacks.fetch_add(1, Ordering::Relaxed);
    }

    /// Count one glitch.
    #[inline]
    pub(crate) fn add_xrun(&self) {
        self.xruns.fetch_add(1, Ordering::Relaxed);
    }

    /// Record a stream error (from the error callback).
    pub(crate) fn report(&self, kind: ErrorKind) {
        match classify(kind) {
            ErrorClass::Ignore => {}
            ErrorClass::Xrun => self.add_xrun(),
            ErrorClass::Fatal(code) => self.fail(code),
        }
    }

    /// Mark the stream as dead.
    pub(crate) fn fail(&self, code: u8) {
        self.code.store(code, Ordering::Relaxed);
        self.failed.store(true, Ordering::Release);
    }

    /// Failure reason, if the stream died.
    pub(crate) fn failure(&self) -> Option<&'static str> {
        if self.failed.load(Ordering::Acquire) { Some(describe(self.code.load(Ordering::Relaxed))) } else { None }
    }

    /// Glitches so far.
    pub(crate) fn xruns(&self) -> u32 {
        self.xruns.load(Ordering::Relaxed)
    }

    /// Callbacks so far.
    pub(crate) fn callbacks(&self) -> u64 {
        self.callbacks.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classification() {
        assert_eq!(classify(ErrorKind::DeviceChanged), ErrorClass::Ignore);
        assert_eq!(classify(ErrorKind::Xrun), ErrorClass::Xrun);
        assert!(matches!(classify(ErrorKind::DeviceNotAvailable), ErrorClass::Fatal(_)));
        assert!(matches!(classify(ErrorKind::Other), ErrorClass::Fatal(_)));
    }

    #[test]
    fn health_records() {
        let h = StreamHealth::default();
        h.beat();
        h.report(ErrorKind::Xrun);
        h.report(ErrorKind::DeviceChanged);
        assert_eq!(h.callbacks(), 1);
        assert_eq!(h.xruns(), 1);
        assert!(h.failure().is_none());
        h.report(ErrorKind::DeviceNotAvailable);
        assert_eq!(h.failure(), Some("device disconnected"));
    }
}
