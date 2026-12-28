package app.sounder.deck.filter

import app.sounder.deck.protocol.DeckClip
import app.sounder.deck.protocol.Facet
import app.sounder.deck.protocol.FacetDef
import app.sounder.deck.protocol.FacetValue
import java.text.Normalizer

/**
 * A local search + facet filter.
 *
 * @property text free-text search; every whitespace-separated token must match the clip name or one of its
 *   facet values (id or label).
 * @property selected facet key -> selected value ids. Facets are ANDed; values within a facet are ORed.
 */
data class FilterSpec(
    val text: String = "",
    val selected: Map<String, Set<String>> = emptyMap(),
) {
    /** True if any constraint is set. */
    val isActive: Boolean get() = text.isNotBlank() || selected.values.any { it.isNotEmpty() }

    /** Number of selected facet values (for a badge). */
    val selectedCount: Int get() = selected.values.sumOf { it.size }

    /** Whether [value] of [facet] is selected. */
    fun isSelected(facet: String, value: String): Boolean = selected[facet]?.contains(value) == true

    /** Select or unselect one value. */
    fun toggle(facet: String, value: String): FilterSpec {
        val cur = selected[facet].orEmpty()
        val next = if (value in cur) cur - value else cur + value
        val map = if (next.isEmpty()) selected - facet else selected + (facet to next)
        return copy(selected = map)
    }

    /** Clear one facet. */
    fun clear(facet: String): FilterSpec = copy(selected = selected - facet)

    /** Clear the facet selection (keeps the text). */
    fun clearFacets(): FilterSpec = copy(selected = emptyMap())
}

/**
 * Pure facet filtering over [DeckClip.facets] using the snapshot taxonomy, matching the desktop
 * `ClipQuery` semantics: AND across facets, OR within one facet.
 */
object FacetFilter {
    /** True if [clip] satisfies [spec]. [labels] maps `facet -> valueId -> label` for text search. */
    fun matches(clip: DeckClip, spec: FilterSpec, labels: Map<String, Map<String, String>> = emptyMap()): Boolean {
        for ((facet, values) in spec.selected) {
            if (values.isEmpty()) continue
            val clipValues = clip.facets[facet] ?: return false
            if (clipValues.none { it in values }) return false
        }
        val tokens = tokenize(spec.text)
        if (tokens.isEmpty()) return true
        val haystack = searchText(clip, labels)
        return tokens.all { haystack.contains(it) }
    }

    /** Filter [clips] (order preserved). */
    fun apply(clips: List<DeckClip>, spec: FilterSpec, taxonomy: List<FacetDef> = emptyList()): List<DeckClip> {
        if (!spec.isActive) return clips
        val labels = labelIndex(taxonomy)
        return clips.filter { matches(it, spec, labels) }
    }

    /**
     * Per-value counts for [facet]: how many of [clips] would match if that value were (additionally) chosen,
     * evaluating every *other* facet's selection and the text (standard faceted-search counts).
     */
    fun valueCounts(
        clips: List<DeckClip>,
        spec: FilterSpec,
        facet: String,
        taxonomy: List<FacetDef> = emptyList(),
    ): Map<String, Int> {
        val others = spec.clear(facet)
        val labels = labelIndex(taxonomy)
        val counts = HashMap<String, Int>()
        for (clip in clips) {
            if (!matches(clip, others, labels)) continue
            for (v in clip.facets[facet].orEmpty().toSet()) counts[v] = (counts[v] ?: 0) + 1
        }
        return counts
    }

    /**
     * Facets to show in the filter sheet: those with values whose `shownForCategories` is empty or intersects
     * the selected `category` values. Order follows the taxonomy.
     */
    fun visibleFacets(taxonomy: List<FacetDef>, spec: FilterSpec): List<FacetDef> {
        val categories = spec.selected[Facet.Category.key].orEmpty()
        return taxonomy.filter { def ->
            def.values.isNotEmpty() &&
                (def.shownForCategories.isEmpty() || def.shownForCategories.any { it in categories })
        }
    }

    /**
     * Values of [def] to offer as chips: hidden-by-default values are omitted unless already selected
     * (the server filters hidden content, so those chips would match nothing anyway).
     */
    fun visibleValues(def: FacetDef, spec: FilterSpec): List<FacetValue> =
        def.values.filter { !it.hiddenByDefault || spec.isSelected(def.facet, it.id) }

    /**
     * Drop selections that are no longer visible (e.g. a Valorant-only facet after unselecting the
     * Valorant category), so invisible constraints never filter silently.
     */
    fun pruneHidden(taxonomy: List<FacetDef>, spec: FilterSpec): FilterSpec {
        if (taxonomy.isEmpty()) return spec
        val visible = visibleFacets(taxonomy, spec).map { it.facet }.toSet()
        val known = taxonomy.map { it.facet }.toSet()
        val kept = spec.selected.filterKeys { it in visible || it !in known }
        return if (kept.size == spec.selected.size) spec else spec.copy(selected = kept)
    }

    /** `facet -> valueId -> label` for text search over facet labels. */
    fun labelIndex(taxonomy: List<FacetDef>): Map<String, Map<String, String>> =
        taxonomy.associate { def -> def.facet to def.values.associate { it.id to it.label } }

    /** Lowercase, accent-stripped search tokens. */
    fun tokenize(text: String): List<String> =
        fold(text).split(' ', '\t', '\n').filter { it.isNotEmpty() }

    private fun searchText(clip: DeckClip, labels: Map<String, Map<String, String>>): String = buildString {
        append(fold(clip.name))
        for ((facet, values) in clip.facets) {
            val facetLabels = labels[facet]
            for (v in values) {
                append(' ').append(fold(v))
                facetLabels?.get(v)?.let { append(' ').append(fold(it)) }
            }
        }
    }

    private val combiningMarks = Regex("\\p{Mn}+")

    /** Case- and accent-insensitive form used for matching. */
    fun fold(s: String): String =
        combiningMarks.replace(Normalizer.normalize(s, Normalizer.Form.NFD), "").lowercase()
}
