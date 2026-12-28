package app.sounder.deck.protocol

/**
 * A filterable dimension of a clip. Mirrors the Rust `Facet` enum; [key] is its camelCase JSON key.
 *
 * On the wire facets appear as map keys (`DeckClip.facets`, `ClipQuery.facets`) and as `FacetDef.facet`.
 * The Kotlin model keeps those as strings so that facets added by a newer desktop still decode; use
 * [fromKey] to map a key back to a known facet.
 */
enum class Facet(val key: String, val derived: Boolean) {
    Category("category", false),
    MemeType("memeType", false),
    Mood("mood", false),
    Agent("agent", false),
    Role("role", false),
    LineType("lineType", false),
    Language("language", false),
    Era("era", false),
    Custom("custom", false),
    Length("length", true),
    Loudness("loudness", true),
    Source("source", true),
    License("license", true),
    ContentRating("contentRating", true),
    Status("status", true),
    ;

    companion object {
        /** The facet for a JSON key, or `null` for keys this client does not know. */
        fun fromKey(key: String): Facet? = entries.firstOrNull { it.key == key }
    }
}
