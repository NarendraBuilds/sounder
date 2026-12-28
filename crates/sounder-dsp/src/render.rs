//! Offline rendering of a clip with its non-destructive settings (PRD FR-3.4).
//! Order: trim → speed (varispeed, changes pitch) → pitch shift (duration-preserving) →
//! gain (normalization + user volume) → fades.

use sounder_model::ClipSettings;

/// Render `source` (mono, `sample_rate`) for playback. Output is mono at the same rate.
pub fn render_clip(source: &[f32], sample_rate: u32, settings: &ClipSettings, norm_gain_db: f32) -> Vec<f32> {
    // STUB: trim + gain only.
    let ms = |ms: u32| (ms as u64 * sample_rate as u64 / 1000) as usize;
    let start = ms(settings.start_ms).min(source.len());
    let end = settings.end_ms.map(ms).unwrap_or(source.len()).clamp(start, source.len());
    let g = crate::util::db_to_gain(norm_gain_db + settings.volume_db);
    source[start..end].iter().map(|x| x * g).collect()
}

/// Duration in ms after trim and speed, without rendering.
pub fn rendered_duration_ms(source_len: usize, sample_rate: u32, settings: &ClipSettings) -> u32 {
    let src_ms = (source_len as u64 * 1000 / sample_rate.max(1) as u64) as u32;
    let end = settings.end_ms.unwrap_or(src_ms).min(src_ms);
    let trimmed = end.saturating_sub(settings.start_ms.min(end));
    (trimmed as f32 / settings.speed.clamp(0.25, 4.0)).round() as u32
}
