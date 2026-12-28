//! Real-time thread priority.
//!
//! Windows: registers the calling thread with the Multimedia Class Scheduler Service (MMCSS)
//! task "Pro Audio", the same class WASAPI pro-audio hosts use. Other platforms: `None`
//! (CoreAudio already runs its IO threads at real-time priority).

/// Reverts the priority boost when dropped (Windows: `AvRevertMmThreadCharacteristics`).
///
/// The guard is `Send` so it can live inside an audio-callback closure, but MMCSS registration
/// is per thread: the revert only happens if the guard is dropped on the thread that created it.
/// Dropped anywhere else (e.g. a stream closure torn down on a control thread) it is a no-op,
/// and the OS releases the registration when the audio thread exits.
#[derive(Debug)]
pub struct ProAudioGuard {
    /// MMCSS task handle stored as an integer so the guard is `Send`.
    #[cfg_attr(not(windows), allow(dead_code))]
    handle: usize,
    /// OS id of the registering thread.
    #[cfg_attr(not(windows), allow(dead_code))]
    thread_id: u32,
}

/// Register the calling thread with MMCSS "Pro Audio" (Windows `AvSetMmThreadCharacteristicsW`).
/// Returns `None` when unavailable. Call from the audio callback thread once.
pub fn boost_current_thread_pro_audio() -> Option<ProAudioGuard> {
    #[cfg(windows)]
    {
        win::boost()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
impl Drop for ProAudioGuard {
    fn drop(&mut self) {
        win::revert(self);
    }
}

#[cfg(windows)]
mod win {
    use super::ProAudioGuard;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::{AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, GetCurrentThreadId};
    use windows::core::w;

    pub(super) fn boost() -> Option<ProAudioGuard> {
        let mut task_index = 0u32;
        // SAFETY: the task name is a static NUL-terminated wide string and `task_index` a valid out-pointer.
        let handle = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_index) };
        match handle {
            // `Ok` already guarantees a valid (non-null, non-INVALID_HANDLE_VALUE) handle.
            Ok(h) => Some(ProAudioGuard {
                handle: h.0 as usize,
                // SAFETY: trivially safe query of the calling thread's id.
                thread_id: unsafe { GetCurrentThreadId() },
            }),
            Err(e) => {
                tracing::debug!("MMCSS Pro Audio registration failed: {e}");
                None
            }
        }
    }

    pub(super) fn revert(guard: &ProAudioGuard) {
        // SAFETY: trivially safe query of the calling thread's id.
        if unsafe { GetCurrentThreadId() } != guard.thread_id {
            return;
        }
        // SAFETY: the handle came from a successful `AvSetMmThreadCharacteristicsW` on this thread
        // and is reverted exactly once (the guard is not Clone).
        unsafe {
            let _ = AvRevertMmThreadCharacteristics(HANDLE(guard.handle as *mut core::ffi::c_void));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send<T: Send>() {}

    #[test]
    fn guard_is_send() {
        assert_send::<ProAudioGuard>();
    }

    #[test]
    fn boost_and_drop_never_panics() {
        {
            let guard = boost_current_thread_pro_audio();
            if !cfg!(windows) {
                assert!(guard.is_none());
            }
        } // guard dropped (and reverted on Windows) here
        // A guard moved to another thread must not revert there (and must not panic).
        let guard = boost_current_thread_pro_audio();
        std::thread::spawn(move || {
            let _moved = guard;
        })
        .join()
        .expect("drop on another thread");
    }
}
