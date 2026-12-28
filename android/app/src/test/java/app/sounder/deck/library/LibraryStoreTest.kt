package app.sounder.deck.library

import app.sounder.deck.TestData.clip
import app.sounder.deck.TestData.facetDef
import app.sounder.deck.TestData.page
import app.sounder.deck.TestData.snapshot
import app.sounder.deck.protocol.DeckPageKind
import app.sounder.deck.protocol.DeckPreset
import app.sounder.deck.protocol.ServerMsg
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class LibraryStoreTest {

    private val base = LibraryStore.applySnapshot(
        snapshot(
            version = 10,
            clips = listOf(clip("a", "Airhorn"), clip("b", "bruh"), clip("c", "Crickets")),
            pages = listOf(page("fav", "b", "a", kind = DeckPageKind.Favorites), page("memes", "c", "missing", "a")),
            presets = listOf(DeckPreset("p1", "Robot", "🤖")),
            taxonomy = listOf(facetDef("mood", "funny")),
        ),
    )

    @Test
    fun `snapshot replaces everything`() {
        assertEquals(10L, base.version)
        assertTrue(base.hasSnapshot)
        assertEquals(listOf("a", "b", "c"), base.clips.keys.toList())
        assertEquals(1, base.presets.size)
        assertEquals(1, base.taxonomy.size)

        val next = LibraryStore.applySnapshot(snapshot(3, listOf(clip("z"))))
        assertEquals(3L, next.version)
        assertEquals(setOf("z"), next.clips.keys)
        assertTrue(next.pages.isEmpty())
        assertTrue(next.presets.isEmpty())
        assertFalse(next.awaitingSnapshot)
    }

    @Test
    fun `empty state has no snapshot`() {
        val s = LibraryState()
        assertFalse(s.hasSnapshot)
        assertNull(s.favoritesPage)
        assertTrue(s.allClipsByName.isEmpty())
    }

    @Test
    fun `delta on the current version applies upserts, deletes and version`() {
        val r = LibraryStore.applyDelta(
            base,
            ServerMsg.LibraryDelta(10, 11, upserts = listOf(clip("b", "Bruh 2"), clip("d", "Drum roll")), deletes = listOf("a")),
        )
        assertFalse(r.requestSnapshot)
        assertEquals(11L, r.state.version)
        assertEquals(listOf("b", "c", "d"), r.state.clips.keys.toList())
        assertEquals("Bruh 2", r.state.clips.getValue("b").name)
        assertSame("pages are kept when the delta has none", base.pages, r.state.pages)
    }

    @Test
    fun `delta pages replace the whole page list`() {
        val r = LibraryStore.applyDelta(base, ServerMsg.LibraryDelta(10, 11, pages = listOf(page("only", "c"))))
        assertEquals(listOf("only"), r.state.pages.map { it.id })
        assertNull(r.state.favoritesPage)

        val cleared = LibraryStore.applyDelta(base, ServerMsg.LibraryDelta(10, 11, pages = emptyList()))
        assertTrue(cleared.state.pages.isEmpty())
    }

    @Test
    fun `delete then upsert of the same id keeps the upsert`() {
        val r = LibraryStore.applyDelta(base, ServerMsg.LibraryDelta(10, 11, upserts = listOf(clip("a", "New A")), deletes = listOf("a")))
        assertEquals("New A", r.state.clips.getValue("a").name)
    }

    @Test
    fun `version mismatch requests a snapshot exactly once`() {
        val first = LibraryStore.applyDelta(base, ServerMsg.LibraryDelta(12, 13, upserts = listOf(clip("x"))))
        assertTrue(first.requestSnapshot)
        assertTrue(first.state.awaitingSnapshot)
        assertEquals("nothing applied", base.clips, first.state.clips)
        assertEquals(10L, first.state.version)

        val second = LibraryStore.applyDelta(first.state, ServerMsg.LibraryDelta(13, 14))
        assertFalse(second.requestSnapshot)
        assertTrue(second.state.awaitingSnapshot)

        val older = LibraryStore.applyDelta(first.state, ServerMsg.LibraryDelta(10, 11))
        assertFalse("a delta matching the current version still applies", older.requestSnapshot)
        assertEquals(11L, older.state.version)

        val healed = LibraryStore.reduce(second.state, snapshot(20))
        assertFalse(healed.state.awaitingSnapshot)
        assertFalse(healed.requestSnapshot)
    }

    @Test
    fun `delta before any snapshot requests one`() {
        val r = LibraryStore.applyDelta(LibraryState(), ServerMsg.LibraryDelta(0, 1))
        assertTrue(r.requestSnapshot)
        assertNull(r.state.version)
    }

    @Test
    fun `reduce ignores unrelated messages`() {
        val r = LibraryStore.reduce(base, ServerMsg.ShowPage("x"))
        assertSame(base, r.state)
        assertFalse(r.requestSnapshot)
    }

    @Test
    fun `resetRequest clears only the pending flag`() {
        val waiting = base.copy(awaitingSnapshot = true)
        assertEquals(base, LibraryStore.resetRequest(waiting))
        assertSame(base, LibraryStore.resetRequest(base))
    }

    @Test
    fun `page helpers resolve clips in page order and skip missing ids`() {
        val memes = base.page("memes")!!
        assertEquals(listOf("c", "a"), base.clipsOf(memes).map { it.id })
        assertEquals("fav", base.favoritesPage?.id)
        assertEquals(listOf("b", "a"), base.clipsOf(base.favoritesPage!!).map { it.id })
        assertNull(base.page("nope"))
    }

    @Test
    fun `all clips are sorted by name case-insensitively`() {
        assertEquals(listOf("Airhorn", "bruh", "Crickets"), base.allClipsByName.map { it.name })
    }
}
