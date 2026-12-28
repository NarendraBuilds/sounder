//! The audio-thread side of the engine: the [`AudioGraph`] plus the command ring, shared by
//! whichever driver currently runs blocks (the master output callback, or the timer driver
//! when no output device is open).

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, Ordering};

use sounder_dsp::VoiceChain;
use sounder_model::deck::VolumeTarget;

use crate::graph::{AudioGraph, GraphSettings, VoiceStart};

/// Command ring capacity (control → audio thread).
pub(crate) const COMMAND_RING: usize = 1024;
/// Commands applied per block at most (bounded work per callback).
const MAX_COMMANDS_PER_BLOCK: usize = 256;

/// A control message for the audio thread. Nothing here is dropped on the audio thread:
/// chains and sample buffers end up in the graph's garbage ring.
pub(crate) enum Command {
    Settings(GraphSettings),
    Chain(Box<VoiceChain>),
    FxEnabled(bool),
    FxAudition(bool),
    Ptt(bool),
    AbBypass(bool),
    MicMuted(bool),
    Volume(VolumeTarget, f32),
    MaxPolyphony(usize),
    Play(VoiceStart),
    StopVoice(u64),
    StopAll,
    Panic,
}

/// Graph + command consumer.
pub(crate) struct EngineCore {
    graph: AudioGraph,
    commands: rtrb::Consumer<Command>,
}

impl EngineCore {
    pub(crate) fn new(graph: AudioGraph, commands: rtrb::Consumer<Command>) -> Self {
        Self { graph, commands }
    }

    /// Apply pending control messages.
    pub(crate) fn drain_commands(&mut self) {
        for _ in 0..MAX_COMMANDS_PER_BLOCK {
            let Ok(cmd) = self.commands.pop() else { break };
            let g = &mut self.graph;
            match cmd {
                Command::Settings(s) => g.apply_settings(&s),
                Command::Chain(chain) => {
                    g.set_chain(chain);
                }
                Command::FxEnabled(on) => g.set_fx_enabled(on),
                Command::FxAudition(on) => g.set_fx_audition(on),
                Command::Ptt(held) => g.set_ptt(held),
                Command::AbBypass(held) => g.set_ab_bypass(held),
                Command::MicMuted(muted) => g.set_mic_muted(muted),
                Command::Volume(target, db) => g.set_volume(target, db),
                Command::MaxPolyphony(n) => g.set_max_polyphony(n),
                Command::Play(start) => g.play(start),
                Command::StopVoice(id) => g.stop_voice(id),
                Command::StopAll => g.stop_all(),
                Command::Panic => g.panic(),
            }
        }
    }

    /// Apply commands, then process one block.
    pub(crate) fn process(&mut self, mic: &[f32], virtual_out: &mut [f32], monitor_out: &mut [f32]) {
        self.drain_commands();
        self.graph.process_block(mic, virtual_out, monitor_out);
    }

    /// See [`AudioGraph::prime_thread`].
    pub(crate) fn prime_thread(&mut self) {
        self.graph.prime_thread();
    }

    /// Direct graph access (control thread, only while no driver runs).
    pub(crate) fn graph_mut(&mut self) -> &mut AudioGraph {
        &mut self.graph
    }
}

/// Single-owner cell with a non-blocking try-acquire. The audio thread never waits: if the
/// cell is busy it outputs silence for that block.
pub(crate) struct CoreCell {
    busy: AtomicBool,
    core: UnsafeCell<EngineCore>,
}

// SAFETY: access to `core` is serialized by the `busy` flag (acquire on entry, release on exit),
// so at most one thread touches the `EngineCore` at a time; `EngineCore` itself is `Send`.
unsafe impl Sync for CoreCell {}

const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<EngineCore>();
};

impl CoreCell {
    pub(crate) fn new(core: EngineCore) -> Self {
        Self { busy: AtomicBool::new(false), core: UnsafeCell::new(core) }
    }

    /// Run `f` with exclusive access, or return `None` immediately if another thread holds it.
    pub(crate) fn try_with<R>(&self, f: impl FnOnce(&mut EngineCore) -> R) -> Option<R> {
        if self.busy.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            return None;
        }
        struct Release<'a>(&'a AtomicBool);
        impl Drop for Release<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _release = Release(&self.busy);
        // SAFETY: the successful compare-exchange above gives this thread exclusive access
        // until `_release` is dropped.
        let core = unsafe { &mut *self.core.get() };
        Some(f(core))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{GraphConfig, GraphSettings};

    fn cell() -> (CoreCell, rtrb::Producer<Command>) {
        let (graph, _channels) = AudioGraph::new(GraphConfig::default(), &GraphSettings::default());
        let (tx, rx) = rtrb::RingBuffer::new(COMMAND_RING);
        (CoreCell::new(EngineCore::new(graph, rx)), tx)
    }

    #[test]
    fn try_with_is_exclusive_and_non_blocking() {
        let (cell, _tx) = cell();
        let nested = cell.try_with(|_| cell.try_with(|_| ()).is_none());
        assert_eq!(nested, Some(true));
        assert!(cell.try_with(|_| ()).is_some(), "released after use");
    }

    #[test]
    fn released_after_panic() {
        let (cell, _tx) = cell();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            cell.try_with(|_| panic!("boom"));
        }));
        assert!(r.is_err());
        assert!(cell.try_with(|_| ()).is_some());
    }

    #[test]
    fn commands_are_applied_before_the_block() {
        let (cell, mut tx) = cell();
        tx.push(Command::MaxPolyphony(3)).ok();
        tx.push(Command::FxEnabled(false)).ok();
        let mut virt = [0.0f32; 480];
        let mut mon = [0.0f32; 480];
        cell.try_with(|c| c.process(&[0.0; 480], &mut virt, &mut mon));
        let (poly, fx) = cell.try_with(|c| (c.graph_mut().max_polyphony(), c.graph_mut().fx_enabled())).unwrap_or_default();
        assert_eq!(poly, 3);
        assert!(!fx);
    }
}
