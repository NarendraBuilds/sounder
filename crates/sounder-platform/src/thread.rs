//! Real-time thread priority.

/// Reverts the priority boost when dropped (Windows: `AvRevertMmThreadCharacteristics`).
pub struct ProAudioGuard {
    _private: (),
}

/// Register the calling thread with MMCSS "Pro Audio" (Windows `AvSetMmThreadCharacteristicsW`).
/// Returns `None` when unavailable. Call from the audio callback thread once.
pub fn boost_current_thread_pro_audio() -> Option<ProAudioGuard> {
    // STUB
    None
}
