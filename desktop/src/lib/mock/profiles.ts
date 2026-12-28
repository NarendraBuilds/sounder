/** Mirror of `sounder_model::builtin_profiles()`. */
import type { GameBind, Profile } from "../../bindings";

const binds = (list: [string, string][]): GameBind[] => list.map(([accelerator, action]) => ({ accelerator, action }));

const WASD: [string, string][] = [
  ["W", "Move forward"],
  ["A", "Move left"],
  ["S", "Move backward"],
  ["D", "Move right"],
];

function profile(p: Omit<Profile, "builtin" | "presetId" | "deckPageId"> & Partial<Pick<Profile, "presetId" | "deckPageId">>): Profile {
  return { builtin: true, presetId: null, deckPageId: null, ...p };
}

/** Built-in profiles shipped with the app. */
export function builtinProfiles(): Profile[] {
  return [
    profile({ id: "pr_default", name: "Default", emoji: "🖥️", exeNames: [], competitive: false, gameBinds: [], setupHint: null }),
    profile({
      id: "pr_valorant",
      name: "VALORANT",
      emoji: "🎯",
      exeNames: ["VALORANT-Win64-Shipping.exe"],
      competitive: true,
      gameBinds: binds([
        ...WASD,
        ["Space", "Jump"],
        ["Shift", "Walk"],
        ["Control", "Crouch"],
        ["C", "Ability 1"],
        ["Q", "Ability 2"],
        ["E", "Signature ability"],
        ["X", "Ultimate"],
        ["F", "Use/Equip spike"],
        ["G", "Drop"],
        ["R", "Reload"],
        ["B", "Buy menu"],
        ["Tab", "Scoreboard"],
        ["M", "Map"],
        ["Z", "Ping/Radio wheel"],
        ["Comma", "Radio commands"],
        ["1", "Primary"],
        ["2", "Secondary"],
        ["3", "Melee"],
        ["4", "Spike"],
        ["V", "Team voice (push-to-talk)"],
        ["U", "Party voice (push-to-talk)"],
        ["Y", "Team chat"],
        ["Enter", "Chat"],
        ["T", "Spray"],
        ["Escape", "Menu"],
        ["Alt+Tab", "Windows task switch"],
      ]),
      setupHint:
        "VALORANT → Settings → Audio → Voice Chat: set Input Device to the virtual mic " +
        "(e.g. 'CABLE Output (VB-Audio Virtual Cable)'). Set Party/Team Voice Activation to " +
        "'Open Mic' and use Sounder's push-to-talk key, or keep game PTT and hold it while clips play.",
    }),
    profile({
      id: "pr_cs2",
      name: "Counter-Strike 2",
      emoji: "💣",
      exeNames: ["cs2.exe"],
      competitive: true,
      gameBinds: binds([
        ...WASD,
        ["Space", "Jump"],
        ["Shift", "Walk"],
        ["Control", "Crouch"],
        ["E", "Use"],
        ["R", "Reload"],
        ["G", "Drop"],
        ["B", "Buy menu"],
        ["Tab", "Scoreboard"],
        ["Q", "Last weapon"],
        ["1", "Primary"],
        ["2", "Secondary"],
        ["3", "Knife"],
        ["4", "Grenades"],
        ["5", "Bomb"],
        ["K", "Voice (push-to-talk)"],
        ["Y", "Chat"],
        ["U", "Team chat"],
      ]),
      setupHint:
        "CS2 → Settings → Audio → Voice: pick the virtual mic as the Windows default " +
        "communications/recording device (CS2 uses the Windows default input).",
    }),
    profile({
      id: "pr_fortnite",
      name: "Fortnite",
      emoji: "🪂",
      exeNames: ["FortniteClient-Win64-Shipping.exe"],
      competitive: false,
      gameBinds: binds([...WASD, ["Space", "Jump"], ["E", "Interact"], ["R", "Reload"], ["Q", "Build"], ["F", "Pickaxe"]]),
      setupHint: "Fortnite → Settings → Audio → Voice Chat Input Device: choose the virtual mic.",
    }),
    profile({
      id: "pr_apex",
      name: "Apex Legends",
      emoji: "🦾",
      exeNames: ["r5apex.exe", "r5apex_dx12.exe"],
      competitive: true,
      gameBinds: binds([
        ...WASD,
        ["Space", "Jump"],
        ["Q", "Tactical"],
        ["Z", "Ultimate"],
        ["E", "Interact"],
        ["R", "Reload"],
        ["G", "Grenade"],
        ["T", "Push to talk"],
      ]),
      setupHint: "Apex uses the Windows default recording device: set the virtual mic as default.",
    }),
    profile({
      id: "pr_overwatch",
      name: "Overwatch 2",
      emoji: "🛡️",
      exeNames: ["Overwatch.exe"],
      competitive: true,
      gameBinds: binds([
        ...WASD,
        ["Space", "Jump"],
        ["Shift", "Ability 1"],
        ["E", "Ability 2"],
        ["Q", "Ultimate"],
        ["R", "Reload"],
      ]),
      setupHint: "Overwatch 2 → Options → Sound → Voice Chat Devices: pick the virtual mic.",
    }),
    profile({
      id: "pr_discord",
      name: "Discord",
      emoji: "💬",
      exeNames: ["Discord.exe"],
      competitive: false,
      gameBinds: [],
      setupHint:
        "Discord → User Settings → Voice & Video → Input Device: choose the virtual mic. " +
        "Turn off Discord's noise suppression if Sounder's is on.",
    }),
  ];
}
