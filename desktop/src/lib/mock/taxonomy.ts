/** Mock of `sounder_model::taxonomy()` (kept value-for-value identical to the Rust source). */
import type { Facet, FacetDef, FacetValue } from "../../bindings";
import { isDerivedFacet } from "../facets";
import { VALORANT_AGENTS } from "../valorant";

function v(id: string, label: string, emoji = "", description = ""): FacetValue {
  return { id, label, emoji: emoji || null, description: description || null, hiddenByDefault: false };
}

function hidden(fv: FacetValue): FacetValue {
  return { ...fv, hiddenByDefault: true };
}

function def(facet: Facet, label: string, multi: boolean, shownFor: string[], values: FacetValue[]): FacetDef {
  return { facet, label, derived: isDerivedFacet(facet), multi, shownForCategories: shownFor, values };
}

/** The built-in taxonomy. */
export function mockTaxonomy(): FacetDef[] {
  const agents = VALORANT_AGENTS.map(([id, name]) => v(id, name));
  agents.push(v("announcer", "Announcer", "📢", "Non-agent game voice"));
  agents.push(v("system", "System / UI", "🖥️", "Menu, round and UI sounds"));
  return [
    def("category", "Category", false, [], [
      v("memes", "Memes", "😂"),
      v("valorant", "Valorant", "🎯"),
      v("gaming", "Gaming (other)", "🎮"),
      v("sfx", "SFX", "💥"),
      v("music-stings", "Music Stings", "🎵"),
      v("movie-tv", "Movie / TV", "🎬"),
      v("anime", "Anime", "🍥"),
      v("custom", "Custom", "⭐"),
    ]),
    def("memeType", "Meme type", true, ["memes"], [
      v("reaction", "Reaction / Impact", "💥", "Punctuation sounds: vine boom, bruh, metal pipe"),
      v("fail-sad", "Fail / Sad", "😭", "Sad violin, fail horn, moye moye"),
      v("hype-victory", "Hype / Victory", "🔥", "Airhorn, let's gooo, sheesh"),
      v("taunt-roast", "Taunt / Roast", "😏", "Emotional damage, skill issue"),
      v("suspense", "Suspense / Tension", "😰", "Inception BWAAA, think music"),
      v("confusion-absurd", "Confusion / Absurd", "❓", "Non-sequiturs: huh?, bing chilling"),
      v("wholesome", "Wholesome / Cute", "🥰", "Yay, aww, uwu"),
      v("scare", "Scare / Jump", "👻", "Short loud surprises (always limited)"),
      hidden(v("bass-boosted", "Bass-boosted / Distorted", "🔊", "Intentionally loud versions")),
      v("music-sting", "Music sting / Edit audio", "🎵", "Phonk drops, rizz music"),
      v("movie-tv", "Movie / TV quote", "🎬", "Recognizable lines"),
      v("anime", "Anime", "🍥", "Nani?!, ara ara"),
      v("gaming", "Gaming (non-Valorant)", "🎮", "Minecraft oof, Mario coin, Wasted"),
      v("regional-desi", "Regional / Desi", "🇮🇳", "India-specific trends"),
      v("regional-other", "Regional / Other", "🌍", "LATAM, BR, PH, Arabic, Turkish"),
      v("tts-brainrot", "TTS / Brainrot", "🧠", "TikTok TTS and Gen-Alpha slang"),
      v("vine-classic", "Vine classic", "🌿", "2013–2017 vine audio"),
    ]),
    def("mood", "Mood", true, [], [
      v("hype", "Hype", "🔥"),
      v("funny", "Funny", "😂"),
      v("sad", "Sad", "😢"),
      v("rage", "Rage", "😡"),
      v("wholesome", "Wholesome", "🥰"),
      v("cringe", "Cringe", "😬"),
      v("scary", "Scary", "😱"),
      v("sarcastic", "Sarcastic", "🙄"),
      v("toxic-lite", "Toxic-lite", "☠️"),
    ]),
    def("agent", "Valorant agent", true, ["valorant"], agents),
    def("role", "Valorant role", true, ["valorant"], [
      v("duelist", "Duelist", "⚔️"),
      v("initiator", "Initiator", "🔎"),
      v("controller", "Controller", "🌫️"),
      v("sentinel", "Sentinel", "🛡️"),
    ]),
    def("lineType", "Valorant line type", true, ["valorant"], [
      v("ultimate", "Ultimate", "💫", "Ult activation lines (friendly)"),
      v("ultimate-enemy", "Ultimate – Enemy", "⚠️", "What the enemy team hears"),
      v("ability-callout", "Ability callout", "📣", "Flash, smoke, wall callouts"),
      v("kill", "Kill / Multi-kill", "🎯", "First blood, double, triple, quad"),
      v("ace-clutch", "Ace / Clutch", "🏆"),
      v("spike", "Spike", "💣", "Plant, defuse, spike-down callouts"),
      v("round-start", "Round start / Buy phase", "🛒"),
      v("agent-interaction", "Agent interaction", "🗨️", "Lines between specific agents"),
      v("match-end", "Match start / Victory / Defeat", "🏁"),
      v("select-lock-in", "Select / Lock-in", "🔒", "Agent-select quote"),
      v("announcer-system", "Announcer & System", "📢", "Last round, match point, switching sides"),
      v("sfx", "SFX (non-voice)", "🔫", "Spike beeps, Operator shot, footsteps"),
      v("localized", "Localized VO", "🌐", "Same lines in another language"),
    ]),
    def("language", "Language / Region", true, [], [
      v("en", "English"),
      v("hi", "Hindi"),
      v("ta", "Tamil"),
      v("te", "Telugu"),
      v("es", "Spanish"),
      v("pt-br", "Portuguese (BR)"),
      v("ja", "Japanese"),
      v("ko", "Korean"),
      v("ar", "Arabic"),
      v("tr", "Turkish"),
      v("ru", "Russian"),
      v("fil", "Filipino"),
      v("other", "Other"),
    ]),
    def("era", "Era / Trend", false, [], [
      v("trending", "Trending now", "📈", "Last 30 days"),
      v("2020s", "2020s"),
      v("vine-era", "Vine era (2013–2017)", "🌿"),
      v("classic", "Classic / Evergreen", "🏛️"),
    ]),
    def("custom", "Tags", true, [], []),
    def("length", "Length", false, [], [
      v("micro", "Micro (<1s)"),
      v("short", "Short (1–3s)"),
      v("medium", "Medium (3–8s)"),
      v("long", "Long (>8s)"),
    ]),
    def("loudness", "Loudness", false, [], [
      v("normal", "Normal"),
      v("loud", "Loud / Bass-boosted"),
      hidden(v("ear-rape", "Ear-rape", "", "Hidden unless enabled in settings")),
    ]),
    def("source", "Source", false, [], [
      v("starter-pack", "Sounder Starter Pack"),
      v("local", "Local file"),
      v("myinstants", "Myinstants"),
      v("freesound", "Freesound"),
      v("pixabay", "Pixabay"),
      v("tiktok", "TikTok"),
      v("youtube", "YouTube"),
      v("instagram", "Instagram"),
      v("reddit", "Reddit"),
      v("valorant-wiki", "Valorant Wiki"),
      v("url", "Other URL"),
      v("pack", "Imported pack"),
    ]),
    def("license", "License", false, [], [
      v("cc0", "CC0"),
      v("ccBy", "CC-BY"),
      v("ccByNc", "CC-BY-NC"),
      v("pixabay", "Pixabay License"),
      v("generated", "Generated (CC0)"),
      v("personalUse", "Personal-use import"),
      v("unknown", "Unknown"),
    ]),
    def("contentRating", "Content safety", false, [], [
      v("clean", "Clean"),
      v("mild", "Mild language"),
      hidden(v("explicit", "Explicit / NSFW", "", "Hidden unless enabled in settings")),
    ]),
    def("status", "Status", true, [], [
      v("favorite", "Favorite", "★"),
      v("has-hotkey", "Has hotkey", "⌨️"),
      v("on-deck", "On deck", "📱"),
      v("recently-added", "Recently added", "🆕", "Last 7 days"),
      v("never-played", "Never played"),
      v("misleading", "Gameplay-misleading", "⚠️", "Fair-play flagged clips"),
    ]),
  ];
}
