package app.sounder.deck.pairing

import app.sounder.deck.protocol.DEFAULT_PORT
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PairingCodeAndManualEntryTest {

    @Test
    fun `codes are normalized and validated against the alphabet`() {
        assertEquals("ABCD2345", PairingCode.normalize("abcd2345"))
        assertEquals("ABCD2345", PairingCode.normalize(" ABCD-2345 "))
        assertEquals("ABCD2345", PairingCode.normalize("ab cd\t23 45"))
        assertNull(PairingCode.normalize("ABCD234"))
        assertNull(PairingCode.normalize("ABCD23456"))
        assertNull("0 is not in the alphabet", PairingCode.normalize("ABCD2340"))
        assertNull("O and I are not in the alphabet", PairingCode.normalize("ABCDOI23"))
        assertNull(PairingCode.normalize("ABCD234!"))
        assertNull(PairingCode.normalize(""))
        assertEquals(8, PairingCode.LENGTH)
        assertEquals(32, PairingCode.ALPHABET.toSet().size)
    }

    @Test
    fun `typing filter keeps at most eight valid characters`() {
        assertEquals("ABCD2345", PairingCode.sanitizeTyping("ab-cd 2345xyz"))
        assertEquals("L", PairingCode.sanitizeTyping("o0i1l"))
        assertEquals("", PairingCode.sanitizeTyping(""))
    }

    private fun ok(hosts: String, port: String = "", code: String = "ABCD2345"): ManualEntry.Valid =
        (ManualEntry.validate(hosts, port, code) as ManualEntry.Result.Ok).entry

    private fun problems(hosts: String, port: String = "", code: String = "ABCD2345"): Set<ManualEntry.Problem> =
        (ManualEntry.validate(hosts, port, code) as ManualEntry.Result.Invalid).problems

    @Test
    fun `a single host uses the default port`() {
        assertEquals(ManualEntry.Valid(listOf("192.168.1.10"), DEFAULT_PORT, "ABCD2345"), ok(" 192.168.1.10 ", code = "abcd 2345"))
    }

    @Test
    fun `host port syntax sets the port unless the port field is filled`() {
        assertEquals(5000, ok("192.168.1.10:5000").port)
        assertEquals(6000, ok("192.168.1.10:5000", port = "6000").port)
        assertEquals(ManualEntry.Valid(listOf("fe80::1"), 47821, "ABCD2345"), ok("[fe80::1]:47821"))
        assertEquals(ManualEntry.Valid(listOf("fe80::1"), DEFAULT_PORT, "ABCD2345"), ok("fe80::1"))
        assertEquals(listOf("fe80::1"), ok("[fe80::1]").hosts)
    }

    @Test
    fun `several hosts are split on commas and whitespace and deduplicated`() {
        assertEquals(listOf("a.local", "10.0.0.2", "10.0.0.3"), ok("a.local, 10.0.0.2 10.0.0.3\n10.0.0.2").hosts)
    }

    @Test
    fun `invalid fields are all reported`() {
        assertEquals(setOf(ManualEntry.Problem.NoHost), problems("  "))
        assertEquals(setOf(ManualEntry.Problem.BadHost), problems("host:abc"))
        assertEquals(setOf(ManualEntry.Problem.BadHost), problems("host:"))
        assertEquals(setOf(ManualEntry.Problem.BadHost), problems("[fe80::1"))
        assertEquals(setOf(ManualEntry.Problem.BadHost), problems("[fe80::1]x"))
        assertEquals(setOf(ManualEntry.Problem.BadHost), problems("a/b"))
        assertEquals(setOf(ManualEntry.Problem.BadHost), problems("[]"))
        for (p in listOf("0", "65536", "abc", "-5")) assertEquals(p, setOf(ManualEntry.Problem.BadPort), problems("10.0.0.1", port = p))
        assertEquals(setOf(ManualEntry.Problem.BadCode), problems("10.0.0.1", code = "ABC"))
        assertEquals(
            setOf(ManualEntry.Problem.NoHost, ManualEntry.Problem.BadPort, ManualEntry.Problem.BadCode),
            problems("", port = "x", code = "y"),
        )
    }

    @Test
    fun `host port splitting`() {
        assertEquals("h" to 1, ManualEntry.splitHostPort("h:1"))
        assertEquals("h" to null, ManualEntry.splitHostPort("h"))
        assertEquals("::1" to 80, ManualEntry.splitHostPort("[::1]:80"))
        assertEquals("::1" to null, ManualEntry.splitHostPort("::1"))
        assertNull(ManualEntry.splitHostPort("h:99999"))
        assertNull(ManualEntry.splitHostPort("[::1]:0"))
    }
}
