//! Device-independent processing graph: one call = one engine block.
//! Owned by the audio thread; unit tests drive it directly.

/// STUB: implementer defines `AudioGraph` with
/// `fn process_block(&mut self, mic_in: &[f32], virtual_out: &mut [f32], monitor_out: &mut [f32])`
/// plus voice management, gate, NS, chain swap, ducking, limiter and meters.
pub struct AudioGraph;
