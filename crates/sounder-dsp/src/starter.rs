//! Procedurally generated starter pack (PRD §11.1: we ship no third-party audio).
//! Every sound is synthesized here at 48 kHz mono and licensed CC0 (`License::Generated`).

use std::collections::BTreeMap;

use sounder_model::Facet;

pub struct StarterSound {
    /// Stable key, used to make installation idempotent (e.g. `airhorn`).
    pub key: &'static str,
    pub name: String,
    pub emoji: String,
    pub color: String,
    pub tags: BTreeMap<Facet, Vec<String>>,
    /// Mono, 48 kHz.
    pub samples: Vec<f32>,
}

/// Generate the starter pack (deterministic output).
pub fn starter_pack() -> Vec<StarterSound> {
    // STUB: implementer adds ~20 synthesized sounds (airhorn, sad trombone, rimshot, deep boom,
    // laser, coin, buzzer, ding, alarm, drumroll, whoosh, …).
    Vec::new()
}
