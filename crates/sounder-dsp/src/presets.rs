//! Built-in voice presets (PRD FR-2.1). IDs are stable: settings and hotkeys reference them.

use sounder_model::{ChainSpec, Preset};

/// IDs of the built-in presets, in display order. `p_female_natural` is the default preset.
pub const BUILTIN_PRESET_IDS: &[&str] = &[
    "p_female_natural",
    "p_female_bright",
    "p_male_deep",
    "p_child",
    "p_bass_earthquake",
    "p_robot",
    "p_radio",
    "p_telephone",
    "p_megaphone",
    "p_demon",
    "p_helium",
    "p_alien",
    "p_echo",
    "p_cave",
    "p_stadium",
    "p_autotune",
    "p_ghost",
    "p_old_radio_crunch",
];

/// The built-in presets with tuned chains. Every id in [`BUILTIN_PRESET_IDS`] appears exactly once.
pub fn builtin_presets() -> Vec<Preset> {
    // STUB: empty chains. Implementer fills in tuned chains per PRD FR-2.1.
    BUILTIN_PRESET_IDS
        .iter()
        .map(|id| Preset {
            id: (*id).into(),
            name: id.trim_start_matches("p_").replace('_', " "),
            description: String::new(),
            emoji: "🎙️".into(),
            builtin: true,
            requires_gpu: false,
            chain: ChainSpec::default(),
        })
        .collect()
}
