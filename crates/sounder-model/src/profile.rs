//! Game profiles (PRD FR-5.5): auto-switch hotkeys, voice preset, deck page and fair-play rules
//! based on the foreground executable name. Detection uses the process image name only.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{PresetId, ProfileId};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct Profile {
    pub id: ProfileId,
    pub name: String,
    pub emoji: String,
    pub builtin: bool,
    /// Executable file names matched case-insensitively against the foreground process,
    /// e.g. `VALORANT-Win64-Shipping.exe`. Empty = never auto-activates (the default profile).
    pub exe_names: Vec<String>,
    /// Preset to switch to when this profile activates (`None` = keep current).
    pub preset_id: Option<PresetId>,
    /// Deck page to show when this profile activates.
    pub deck_page_id: Option<String>,
    /// Competitive titles: hide `misleading` clips and disallow auto-press-PTT (PRD §11.2–11.3).
    pub competitive: bool,
    /// Game binds used for hotkey conflict detection (accelerator, action label).
    pub game_binds: Vec<GameBind>,
    /// Instructions shown in onboarding for routing this game's voice chat through Sounder.
    pub setup_hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct GameBind {
    pub accelerator: String,
    pub action: String,
}

pub const DEFAULT_PROFILE_ID: &str = "pr_default";
pub const VALORANT_PROFILE_ID: &str = "pr_valorant";

fn binds(list: &[(&str, &str)]) -> Vec<GameBind> {
    list.iter().map(|(a, b)| GameBind { accelerator: (*a).into(), action: (*b).into() }).collect()
}

/// Built-in profiles shipped with the app.
pub fn builtin_profiles() -> Vec<Profile> {
    vec![
        Profile {
            id: DEFAULT_PROFILE_ID.into(),
            name: "Default".into(),
            emoji: "🖥️".into(),
            builtin: true,
            exe_names: vec![],
            preset_id: None,
            deck_page_id: None,
            competitive: false,
            game_binds: vec![],
            setup_hint: None,
        },
        Profile {
            id: VALORANT_PROFILE_ID.into(),
            name: "VALORANT".into(),
            emoji: "🎯".into(),
            builtin: true,
            exe_names: vec!["VALORANT-Win64-Shipping.exe".into()],
            preset_id: None,
            deck_page_id: None,
            competitive: true,
            game_binds: binds(&[
                ("W", "Move forward"), ("A", "Move left"), ("S", "Move backward"), ("D", "Move right"),
                ("Space", "Jump"), ("Shift", "Walk"), ("Control", "Crouch"),
                ("C", "Ability 1"), ("Q", "Ability 2"), ("E", "Signature ability"), ("X", "Ultimate"),
                ("F", "Use/Equip spike"), ("G", "Drop"), ("R", "Reload"), ("B", "Buy menu"),
                ("Tab", "Scoreboard"), ("M", "Map"), ("Z", "Ping/Radio wheel"), ("Comma", "Radio commands"),
                ("1", "Primary"), ("2", "Secondary"), ("3", "Melee"), ("4", "Spike"),
                ("V", "Team voice (push-to-talk)"), ("U", "Party voice (push-to-talk)"),
                ("Y", "Team chat"), ("Enter", "Chat"), ("T", "Spray"), ("Escape", "Menu"),
                ("Alt+Tab", "Windows task switch"),
            ]),
            setup_hint: Some(
                "VALORANT → Settings → Audio → Voice Chat: set Input Device to the virtual mic \
                 (e.g. 'CABLE Output (VB-Audio Virtual Cable)'). Set Party/Team Voice Activation to \
                 'Open Mic' and use Sounder's push-to-talk key, or keep game PTT and hold it while clips play."
                    .into(),
            ),
        },
        Profile {
            id: "pr_cs2".into(),
            name: "Counter-Strike 2".into(),
            emoji: "💣".into(),
            builtin: true,
            exe_names: vec!["cs2.exe".into()],
            preset_id: None,
            deck_page_id: None,
            competitive: true,
            game_binds: binds(&[
                ("W", "Move forward"), ("A", "Move left"), ("S", "Move backward"), ("D", "Move right"),
                ("Space", "Jump"), ("Shift", "Walk"), ("Control", "Crouch"), ("E", "Use"),
                ("R", "Reload"), ("G", "Drop"), ("B", "Buy menu"), ("Tab", "Scoreboard"),
                ("Q", "Last weapon"), ("1", "Primary"), ("2", "Secondary"), ("3", "Knife"),
                ("4", "Grenades"), ("5", "Bomb"), ("K", "Voice (push-to-talk)"), ("Y", "Chat"), ("U", "Team chat"),
            ]),
            setup_hint: Some("CS2 → Settings → Audio → Voice: pick the virtual mic as the Windows default \
                communications/recording device (CS2 uses the Windows default input).".into()),
        },
        Profile {
            id: "pr_fortnite".into(),
            name: "Fortnite".into(),
            emoji: "🪂".into(),
            builtin: true,
            exe_names: vec!["FortniteClient-Win64-Shipping.exe".into()],
            preset_id: None,
            deck_page_id: None,
            competitive: false,
            game_binds: binds(&[("W", "Move forward"), ("A", "Move left"), ("S", "Move backward"), ("D", "Move right"),
                ("Space", "Jump"), ("E", "Interact"), ("R", "Reload"), ("Q", "Build"), ("F", "Pickaxe")]),
            setup_hint: Some("Fortnite → Settings → Audio → Voice Chat Input Device: choose the virtual mic.".into()),
        },
        Profile {
            id: "pr_apex".into(),
            name: "Apex Legends".into(),
            emoji: "🦾".into(),
            builtin: true,
            exe_names: vec!["r5apex.exe".into(), "r5apex_dx12.exe".into()],
            preset_id: None,
            deck_page_id: None,
            competitive: true,
            game_binds: binds(&[("W", "Move forward"), ("A", "Move left"), ("S", "Move backward"), ("D", "Move right"),
                ("Space", "Jump"), ("Q", "Tactical"), ("Z", "Ultimate"), ("E", "Interact"), ("R", "Reload"),
                ("G", "Grenade"), ("T", "Push to talk")]),
            setup_hint: Some("Apex uses the Windows default recording device: set the virtual mic as default.".into()),
        },
        Profile {
            id: "pr_overwatch".into(),
            name: "Overwatch 2".into(),
            emoji: "🛡️".into(),
            builtin: true,
            exe_names: vec!["Overwatch.exe".into()],
            preset_id: None,
            deck_page_id: None,
            competitive: true,
            game_binds: binds(&[("W", "Move forward"), ("A", "Move left"), ("S", "Move backward"), ("D", "Move right"),
                ("Space", "Jump"), ("Shift", "Ability 1"), ("E", "Ability 2"), ("Q", "Ultimate"), ("R", "Reload")]),
            setup_hint: Some("Overwatch 2 → Options → Sound → Voice Chat Devices: pick the virtual mic.".into()),
        },
        Profile {
            id: "pr_discord".into(),
            name: "Discord".into(),
            emoji: "💬".into(),
            builtin: true,
            exe_names: vec!["Discord.exe".into()],
            preset_id: None,
            deck_page_id: None,
            competitive: false,
            game_binds: vec![],
            setup_hint: Some("Discord → User Settings → Voice & Video → Input Device: choose the virtual mic. \
                Turn off Discord's noise suppression if Sounder's is on.".into()),
        },
    ]
}
