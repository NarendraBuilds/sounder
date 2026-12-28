package app.sounder.deck.security

import app.sounder.deck.TestData.FP
import app.sounder.deck.TestData.OTHER_FP
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FingerprintTest {

    @Test
    fun `sha256 of known input`() {
        assertEquals(
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            Fingerprint.sha256Hex("abc".toByteArray()),
        )
        assertEquals(Fingerprint.HEX_LENGTH, Fingerprint.sha256Hex(ByteArray(0)).length)
    }

    @Test
    fun `hex encoding is lowercase and zero padded`() {
        assertEquals("000fff7f80", Fingerprint.toHex(byteArrayOf(0, 15, -1, 127, -128)))
        assertEquals("", Fingerprint.toHex(ByteArray(0)))
    }

    @Test
    fun `normalize strips separators and lowercases`() {
        assertEquals(FP, Fingerprint.normalize(FP))
        assertEquals(FP, Fingerprint.normalize(FP.uppercase()))
        assertEquals(FP, Fingerprint.normalize(FP.chunked(2).joinToString(":")))
        assertEquals(FP, Fingerprint.normalize(FP.uppercase().chunked(4).joinToString(" ")))
        assertEquals(FP, Fingerprint.normalize(FP.chunked(8).joinToString("-")))
    }

    @Test
    fun `normalize rejects wrong length or non hex`() {
        assertNull(Fingerprint.normalize(""))
        assertNull(Fingerprint.normalize(FP.dropLast(2)))
        assertNull(Fingerprint.normalize(FP + "00"))
        assertNull(Fingerprint.normalize(FP.replaceFirst('a', 'g')))
        assertNull(Fingerprint.normalize(FP.replaceFirst('a', '.')))
    }

    @Test
    fun `matches compares normalized forms`() {
        assertTrue(Fingerprint.matches(FP, FP.uppercase().chunked(2).joinToString(":")))
        assertFalse(Fingerprint.matches(FP, OTHER_FP))
        assertFalse(Fingerprint.matches("bad", "bad"))
        assertFalse(Fingerprint.matches(FP, "bad"))
    }

    @Test
    fun `grouped display`() {
        val g = Fingerprint.grouped(FP)
        assertEquals("0123 4567 89AB CDEF 0123 4567 89AB CDEF 0123 4567 89AB CDEF 0123 4567 89AB CDEF", g)
        assertEquals("0123456789ABCDEF:" + "0123456789ABCDEF:".repeat(2) + "0123456789ABCDEF", Fingerprint.grouped(FP, 16, ":"))
        assertEquals(FP.uppercase(), Fingerprint.grouped(FP, 0))
        assertEquals("AB CD", Fingerprint.grouped("ab:cd", 2))
    }

    @Test
    fun `short fingerprint is the first eight hex characters grouped`() {
        assertEquals("0123 4567", Fingerprint.short(FP))
        assertEquals("0123 4567", Fingerprint.short(FP.uppercase().chunked(2).joinToString(":")))
        assertEquals(Fingerprint.SHORT_LENGTH, Fingerprint.short(FP).replace(" ", "").length)
        // Character for character what the desktop shows (sounder-server `fingerprint_short`).
        assertEquals("AB12 CD34", Fingerprint.short("ab12cd34" + "0".repeat(56)))
    }

    @Test
    fun `display lines are four rows of four groups`() {
        val lines = Fingerprint.displayLines(FP)
        assertEquals(4, lines.size)
        assertTrue(lines.all { it == "0123 4567 89AB CDEF" })
        assertEquals(16, Fingerprint.displayLines(FP, groupsPerLine = 1).size)
        assertEquals(16, Fingerprint.displayLines(FP, groupsPerLine = 0).size)
    }

    @Test
    fun `short fingerprint comparison`() {
        assertTrue(Fingerprint.matchesShort(FP, "0123 4567"))
        assertTrue(Fingerprint.matchesShort(FP, "01:23:45:67"))
        assertTrue(Fingerprint.matchesShort(FP, "0123456789AB"))
        assertFalse("too short to be meaningful", Fingerprint.matchesShort(FP, "0123"))
        assertFalse(Fingerprint.matchesShort(FP, "1234 5678"))
        assertFalse(Fingerprint.matchesShort("bad", "01234567"))
    }
}
