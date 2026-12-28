package app.sounder.deck.ui.model

import app.sounder.deck.data.DeckPrefs
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class FormattingTest {

    @Test
    fun `durations`() {
        assertEquals("", Formatting.duration(0))
        assertEquals("", Formatting.duration(-5))
        assertEquals("0.1s", Formatting.duration(1))
        assertEquals("0.8s", Formatting.duration(800))
        assertEquals("2.4s", Formatting.duration(2_400))
        assertEquals("9.9s", Formatting.duration(9_940))
        assertEquals("10s", Formatting.duration(9_960))
        assertEquals("12s", Formatting.duration(12_400))
        assertEquals("59s", Formatting.duration(59_499))
        assertEquals("1:00", Formatting.duration(59_500))
        assertEquals("1:05", Formatting.duration(65_000))
        assertEquals("60:00", Formatting.duration(3_600_000))
    }

    @Test
    fun `decibels at half-dB resolution`() {
        assertEquals("0 dB", Formatting.decibels(0f))
        assertEquals("-3.5 dB", Formatting.decibels(-3.5f))
        assertEquals("+2 dB", Formatting.decibels(2f))
        assertEquals("0 dB", Formatting.decibels(-0.2f))
        assertEquals("+0.5 dB", Formatting.decibels(0.3f))
        assertEquals("-0.5 dB", Formatting.decibels(-0.3f))
        assertEquals("-60 dB", Formatting.decibels(-60f))
        assertEquals("-- dB", Formatting.decibels(Float.NaN))
    }

    @Test
    fun `hotkeys are shortened`() {
        assertEquals("", Formatting.hotkey(null))
        assertEquals("", Formatting.hotkey(" "))
        assertEquals("Ctrl+Alt+1", Formatting.hotkey("CommandOrControl+Alt+1"))
        assertEquals("Win+Shift+F5", Formatting.hotkey("Super+Shift+F5"))
        assertEquals("Alt+x", Formatting.hotkey("option + x"))
        assertEquals("Ctrl+Numpad3", Formatting.hotkey("ctrl+Numpad3"))
    }

    @Test
    fun `volumes are clamped to the slider range`() {
        assertEquals(Formatting.MIN_DB, Formatting.clampDb(Float.NaN))
        assertEquals(Formatting.MIN_DB, Formatting.clampDb(-100f))
        assertEquals(Formatting.MAX_DB, Formatting.clampDb(12f))
        assertEquals(-3f, Formatting.clampDb(-3f))
    }
}

class GridSizingTest {

    @Test
    fun `phones in portrait use the preferred column count`() {
        assertEquals(3, GridSizing.columnsFor(360f, 3))
        assertEquals(3, GridSizing.columnsFor(GridSizing.REFERENCE_WIDTH_DP * 1.2f, 3))
        assertEquals(4, GridSizing.columnsFor(Float.NaN, 4))
    }

    @Test
    fun `wider windows scale the column count`() {
        assertEquals(6, GridSizing.columnsFor(800f, 3))
        assertEquals("never fewer than preferred", 2, GridSizing.columnsFor(481f, 2))
        assertEquals(GridSizing.MAX_ADAPTIVE_COLUMNS, GridSizing.columnsFor(2_000f, 4))
    }

    @Test
    fun `preferred columns are clamped to the settings range`() {
        assertEquals(DeckPrefs.MIN_COLUMNS, GridSizing.columnsFor(360f, 0))
        assertEquals(DeckPrefs.MAX_COLUMNS, GridSizing.columnsFor(360f, 50))
    }

    @Test
    fun `emoji size shrinks with more columns`() {
        val sizes = (1..8).map(GridSizing::emojiSizeSp)
        assertEquals(sizes.sortedDescending(), sizes)
        assertEquals(44f, GridSizing.emojiSizeSp(2))
        assertEquals(22f, GridSizing.emojiSizeSp(12))
    }
}

class ReorderTest {

    private val list = listOf("a", "b", "c", "d")

    @Test
    fun `move shifts one element`() {
        assertEquals(listOf("b", "c", "a", "d"), Reorder.move(list, 0, 2))
        assertEquals(listOf("d", "a", "b", "c"), Reorder.move(list, 3, 0))
        assertSame(list, Reorder.move(list, 1, 1))
        assertSame(list, Reorder.move(list, -1, 2))
        assertSame(list, Reorder.move(list, 0, 4))
    }

    @Test
    fun `nudge moves by one and stops at the ends`() {
        assertEquals(listOf("b", "a", "c", "d"), Reorder.nudge(list, "b", -1))
        assertEquals(listOf("a", "c", "b", "d"), Reorder.nudge(list, "b", +1))
        assertSame(list, Reorder.nudge(list, "a", -1))
        assertSame(list, Reorder.nudge(list, "d", +1))
        assertSame(list, Reorder.nudge(list, "zz", +1))
    }

    @Test
    fun `reconcile keeps local order, drops removed ids and appends new ones`() {
        assertEquals(listOf("c", "a", "e"), Reorder.reconcile(listOf("c", "b", "a"), listOf("a", "c", "e")))
        assertEquals(listOf("a", "b"), Reorder.reconcile(emptyList(), listOf("a", "b", "a")))
        assertEquals(emptyList<String>(), Reorder.reconcile(listOf("a"), emptyList()))
        assertEquals(listOf("b", "a"), Reorder.reconcile(listOf("b", "b", "a"), listOf("a", "b")))
    }
}

class TileColorsTest {

    @Test
    fun `parses hex colors`() {
        assertEquals(TileColors.DEFAULT_ARGB, TileColors.parse("#5b6cff"))
        assertEquals(TileColors.DEFAULT_ARGB, TileColors.parse(" 5B6CFF "))
        assertEquals(0xFFFFFFFF.toInt(), TileColors.parse("#fff"))
        assertEquals(0xFF112233.toInt(), TileColors.parse("#123"))
        assertEquals(0x80112233.toInt(), TileColors.parse("#80112233"))
    }

    @Test
    fun `rejects malformed colors`() {
        for (s in listOf(null, "", "#", "#12", "#12345", "#1234567", "#ggg", "red", "#12 34 5")) {
            assertEquals(s.toString(), null, TileColors.parse(s))
        }
        assertEquals(TileColors.DEFAULT_ARGB, TileColors.parseOrDefault("nope"))
        assertEquals(0xFF000000.toInt(), TileColors.parseOrDefault("#000000"))
    }

    @Test
    fun `darken keeps alpha`() {
        assertEquals(0xFF7F7F7F.toInt(), TileColors.darken(0xFFFFFFFF.toInt(), 0.5f))
        assertEquals(0x80000000.toInt(), TileColors.darken(0x80FFFFFF.toInt(), 2f))
        assertEquals(TileColors.DEFAULT_ARGB, TileColors.darken(TileColors.DEFAULT_ARGB, -1f))
    }

    @Test
    fun `text contrast follows luminance`() {
        assertEquals(1.0, TileColors.luminance(0xFFFFFFFF.toInt()), 1e-9)
        assertEquals(0.0, TileColors.luminance(0xFF000000.toInt()), 1e-9)
        assertTrue(TileColors.prefersDarkText(0xFFFFFFFF.toInt()))
        assertTrue(TileColors.prefersDarkText(0xFFFFEB3B.toInt()))
        assertFalse(TileColors.prefersDarkText(0xFF000000.toInt()))
        assertFalse("white text on the default accent", TileColors.prefersDarkText(TileColors.DEFAULT_ARGB))
    }
}
