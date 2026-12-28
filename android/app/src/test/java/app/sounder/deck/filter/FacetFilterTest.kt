package app.sounder.deck.filter

import app.sounder.deck.TestData.clip
import app.sounder.deck.TestData.facetDef
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class FacetFilterTest {

    private val airhorn = clip("a", "Airhorn", mapOf("category" to listOf("meme"), "mood" to listOf("hype", "funny")))
    private val bruh = clip("b", "Bruh", mapOf("category" to listOf("meme"), "mood" to listOf("funny"), "length" to listOf("short")))
    private val jett = clip("c", "Jett: Watch this", mapOf("category" to listOf("valorant"), "agent" to listOf("jett"), "mood" to listOf("hype")))
    private val cafe = clip("d", "Café ambience", mapOf("category" to listOf("ambient")))
    private val all = listOf(airhorn, bruh, jett, cafe)

    private val taxonomy = listOf(
        facetDef("category", "meme", "valorant", "ambient"),
        facetDef("mood", "funny", "hype", "sad"),
        facetDef("agent", "jett", "sage", shownForCategories = listOf("valorant")),
        facetDef("contentRating", "clean", "explicit", hidden = setOf("explicit")),
        facetDef("empty"),
    )

    private fun ids(spec: FilterSpec) = FacetFilter.apply(all, spec, taxonomy).map { it.id }

    @Test
    fun `inactive spec returns the input unchanged`() {
        assertSame(all, FacetFilter.apply(all, FilterSpec(), taxonomy))
        assertFalse(FilterSpec(text = "   ").isActive)
    }

    @Test
    fun `values within one facet are ORed`() {
        val spec = FilterSpec().toggle("category", "meme").toggle("category", "ambient")
        assertEquals(listOf("a", "b", "d"), ids(spec))
    }

    @Test
    fun `facets are ANDed`() {
        val spec = FilterSpec().toggle("category", "meme").toggle("mood", "hype")
        assertEquals(listOf("a"), ids(spec))
        val none = FilterSpec().toggle("category", "ambient").toggle("mood", "funny")
        assertTrue(ids(none).isEmpty())
    }

    @Test
    fun `clips without the facet never match a selection on it`() {
        assertEquals(listOf("b"), ids(FilterSpec().toggle("length", "short")))
    }

    @Test
    fun `text tokens must all match name or facet values and labels`() {
        assertEquals(listOf("c"), ids(FilterSpec(text = "watch")))
        assertEquals(listOf("c"), ids(FilterSpec(text = "JETT this")))
        assertTrue(ids(FilterSpec(text = "jett airhorn")).isEmpty())
        // Facet value ids and their taxonomy labels are searchable ("Label funny" is the fixture label).
        assertEquals(listOf("a", "b"), ids(FilterSpec(text = "funny")))
        assertEquals(listOf("a", "b"), ids(FilterSpec(text = "label funny")))
    }

    @Test
    fun `text search is accent and case insensitive`() {
        assertEquals(listOf("d"), ids(FilterSpec(text = "cafe")))
        assertEquals(listOf("d"), ids(FilterSpec(text = "CAFÉ")))
        assertEquals(listOf("cafe", "ambience"), FacetFilter.tokenize("  Café\tAMBIENCE \n"))
    }

    @Test
    fun `text and facets combine`() {
        assertEquals(listOf("b"), ids(FilterSpec(text = "br", selected = mapOf("mood" to setOf("funny")))))
    }

    @Test
    fun `toggle, clear and counts`() {
        val spec = FilterSpec().toggle("mood", "funny").toggle("mood", "hype").toggle("category", "meme")
        assertEquals(3, spec.selectedCount)
        assertTrue(spec.isSelected("mood", "hype"))
        val untoggled = spec.toggle("mood", "hype").toggle("mood", "funny")
        assertFalse("empty facets are removed", "mood" in untoggled.selected)
        assertEquals(mapOf("category" to setOf("meme")), spec.clear("mood").selected)
        val withText = spec.copy(text = "x").clearFacets()
        assertEquals("x", withText.text)
        assertTrue(withText.selected.isEmpty())
        assertTrue(withText.isActive)
    }

    @Test
    fun `value counts ignore the facet's own selection`() {
        val spec = FilterSpec().toggle("mood", "funny").toggle("category", "meme")
        val moodCounts = FacetFilter.valueCounts(all, spec, "mood", taxonomy)
        // Only category=meme applies when counting mood values.
        assertEquals(mapOf("funny" to 2, "hype" to 1), moodCounts)
        val categoryCounts = FacetFilter.valueCounts(all, spec, "category", taxonomy)
        // Only mood=funny applies when counting categories.
        assertEquals(mapOf("meme" to 2), categoryCounts)
    }

    @Test
    fun `duplicate facet values on a clip count once`() {
        val dup = clip("x", "x", mapOf("mood" to listOf("funny", "funny")))
        assertEquals(mapOf("funny" to 1), FacetFilter.valueCounts(listOf(dup), FilterSpec(), "mood"))
    }

    @Test
    fun `category-scoped facets show only for their categories`() {
        val visible = FacetFilter.visibleFacets(taxonomy, FilterSpec()).map { it.facet }
        assertEquals(listOf("category", "mood", "contentRating"), visible)
        val valorant = FacetFilter.visibleFacets(taxonomy, FilterSpec().toggle("category", "valorant")).map { it.facet }
        assertEquals(listOf("category", "mood", "agent", "contentRating"), valorant)
    }

    @Test
    fun `hidden values are offered only when already selected`() {
        val rating = taxonomy.first { it.facet == "contentRating" }
        assertEquals(listOf("clean"), FacetFilter.visibleValues(rating, FilterSpec()).map { it.id })
        val selected = FilterSpec().toggle("contentRating", "explicit")
        assertEquals(listOf("clean", "explicit"), FacetFilter.visibleValues(rating, selected).map { it.id })
    }

    @Test
    fun `selections on facets that became hidden are pruned`() {
        val spec = FilterSpec().toggle("category", "valorant").toggle("agent", "jett").toggle("future", "x")
        assertSame("nothing hidden yet", spec, FacetFilter.pruneHidden(taxonomy, spec))
        val pruned = FacetFilter.pruneHidden(taxonomy, spec.toggle("category", "valorant"))
        assertEquals("unknown facets are kept", mapOf("future" to setOf("x")), pruned.selected)
        assertSame(spec, FacetFilter.pruneHidden(emptyList(), spec))
    }

    @Test
    fun `label index maps facet values to labels`() {
        val idx = FacetFilter.labelIndex(taxonomy)
        assertEquals("Label jett", idx.getValue("agent").getValue("jett"))
        assertTrue(idx.getValue("empty").isEmpty())
    }
}
