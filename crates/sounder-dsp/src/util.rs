//! Small numeric helpers shared by the DSP modules.

#[inline]
pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

#[inline]
pub fn gain_to_db(gain: f32) -> f32 {
    if gain <= 1e-6 { -120.0 } else { 20.0 * gain.log10() }
}

/// Replace NaN/Inf with 0 and clamp to a sane range so one bad sample can't poison the graph.
#[inline]
pub fn sanitize(x: f32) -> f32 {
    if x.is_finite() { x.clamp(-8.0, 8.0) } else { 0.0 }
}

pub fn ms_to_samples(ms: f32, sample_rate: u32) -> usize {
    ((ms.max(0.0) / 1000.0) * sample_rate as f32).round() as usize
}
