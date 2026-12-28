package app.sounder.deck.pairing

import app.sounder.deck.TestData.FP
import app.sounder.deck.protocol.PairingPayload
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class PairingUriTest {

    private fun ok(raw: String): PairingPayload = when (val r = PairingUri.parse(raw)) {
        is PairingUriResult.Ok -> r.payload
        is PairingUriResult.Invalid -> {
            fail("expected $raw to parse, got ${r.error}")
            throw AssertionError()
        }
    }

    private fun err(raw: String): PairingUriError = when (val r = PairingUri.parse(raw)) {
        is PairingUriResult.Invalid -> r.error
        is PairingUriResult.Ok -> {
            fail("expected $raw to be rejected, got ${r.payload}")
            throw AssertionError()
        }
    }

    private fun uri(
        v: String = "1",
        h: String = "192.168.1.10",
        p: String = "47820",
        c: String = "ABCD2345",
        fp: String = FP,
        id: String = "srv_1a2b",
        n: String = "Gaming%20Rig",
    ) = "sounder://pair?v=$v&h=$h&p=$p&c=$c&fp=$fp&id=$id&n=$n"

    @Test
    fun `parses a Rust-formatted URI with several hosts and a percent-encoded name`() {
        val raw = "sounder://pair?v=1&h=192.168.1.10,10.0.0.5&p=47820&c=ABCD2345&fp=$FP&id=srv_1a2b&n=Gaming%20Rig"
        val p = ok(raw)
        assertEquals(1, p.version)
        assertEquals(listOf("192.168.1.10", "10.0.0.5"), p.hosts)
        assertEquals(47820, p.port)
        assertEquals("ABCD2345", p.code)
        assertEquals(FP, p.certSha256)
        assertEquals("srv_1a2b", p.serverId)
        assertEquals("Gaming Rig", p.serverName)
        assertEquals("formatting reproduces Rust's PairingPayload::to_uri", raw, PairingUri.format(p))
    }

    @Test
    fun `format percent-encodes like Rust and round-trips unicode`() {
        val payload = PairingPayload(
            version = 1,
            hosts = listOf("fe80::1", "192.168.0.2", "my-pc.local"),
            port = 1234,
            code = "ZZZZ9999",
            certSha256 = FP,
            serverId = "srv/ä",
            serverName = "Rig & Stream 🎮 100%",
        )
        val text = PairingUri.format(payload)
        assertTrue(text.contains("h=fe80%3A%3A1,192.168.0.2,my-pc.local"))
        assertTrue(text.contains("id=srv%2F%C3%A4"))
        assertTrue(text.contains("n=Rig%20%26%20Stream%20%F0%9F%8E%AE%20100%25"))
        assertEquals(payload, ok(text))
    }

    @Test
    fun `IPv6 hosts may be bracketed and duplicates are dropped`() {
        val p = ok(uri(h = "%5Bfe80%3A%3A1%5D,fe80%3A%3A1,10.0.0.1,10.0.0.1"))
        assertEquals(listOf("fe80::1", "10.0.0.1"), p.hosts)
    }

    @Test
    fun `implausible hosts are skipped`() {
        assertEquals(listOf("10.0.0.1"), ok(uri(h = "bad%20host,,10.0.0.1,a%2Fb,user%40x")).hosts)
        assertEquals(PairingUriError.MissingHosts, err(uri(h = "bad%20host")))
        assertEquals(PairingUriError.MissingHosts, err(uri(h = "")))
        assertEquals(PairingUriError.MissingHosts, err(uri(h = ",,")))
        assertEquals(PairingUriError.MissingHosts, err("sounder://pair?v=1&p=1&c=ABCD2345&fp=$FP"))
    }

    @Test
    fun `plus decodes as a space and names are trimmed`() {
        assertEquals("Gaming Rig", ok(uri(n = "+Gaming+Rig+")).serverName)
    }

    @Test
    fun `missing id and name fall back gracefully`() {
        val p = ok("sounder://pair?v=1&h=10.0.0.7&p=47820&c=ABCD2345&fp=$FP")
        assertEquals("", p.serverId)
        assertEquals("10.0.0.7", p.serverName)
    }

    @Test
    fun `scheme and host are case-insensitive and extras are tolerated`() {
        assertEquals("Gaming Rig", ok("  SOUNDER://PAIR?" + uri().substringAfter('?') + "  ").serverName)
        assertEquals(47820, ok("sounder://pair/?" + uri().substringAfter('?')).port)
        assertEquals("srv_1a2b", ok(uri() + "&future=1&flag#fragment").serverId)
        // The first occurrence of a parameter wins.
        assertEquals(47820, ok(uri() + "&p=1").port)
    }

    @Test
    fun `code and fingerprint are normalized`() {
        val p = ok(uri(c = "abcd-2345", fp = FP.uppercase().chunked(2).joinToString(":")))
        assertEquals("ABCD2345", p.code)
        assertEquals(FP, p.certSha256)
    }

    @Test
    fun `rejects non pairing URIs`() {
        for (raw in listOf("", "hello", "https://example.com/pair?v=1", "sounder://other?v=1", "sounder://pair", "sounder:pair?v=1", "://pair?v=1")) {
            assertEquals(raw, PairingUriError.NotPairingUri, err(raw))
            assertFalse(PairingUri.looksLikePairingUri(raw))
        }
        assertTrue(PairingUri.looksLikePairingUri(uri()))
    }

    @Test
    fun `rejects unsupported versions`() {
        assertEquals(PairingUriError.UnsupportedVersion, err(uri(v = "2")))
        assertEquals(PairingUriError.UnsupportedVersion, err(uri(v = "0")))
        assertEquals(PairingUriError.UnsupportedVersion, err(uri(v = "x")))
        assertEquals(PairingUriError.UnsupportedVersion, err("sounder://pair?h=1.2.3.4&p=1&c=ABCD2345&fp=$FP"))
        assertEquals(PairingUriError.UnsupportedVersion, err("sounder://pair?"))
    }

    @Test
    fun `rejects bad ports`() {
        for (p in listOf("0", "65536", "-1", "abc", "")) assertEquals(p, PairingUriError.BadPort, err(uri(p = p)))
        assertEquals(65535, ok(uri(p = "65535")).port)
    }

    @Test
    fun `rejects bad codes`() {
        for (c in listOf("ABC", "ABCD23456", "ABCD2340", "ABCDI234", "", "%20")) assertEquals(c, PairingUriError.BadCode, err(uri(c = c)))
        assertEquals(PairingUriError.BadCode, err("sounder://pair?v=1&h=1.2.3.4&p=1&fp=$FP"))
    }

    @Test
    fun `rejects bad fingerprints`() {
        for (fp in listOf("", "abc", FP.dropLast(1), FP + "0", FP.replaceFirst('0', 'g'))) {
            assertEquals(fp, PairingUriError.BadFingerprint, err(uri(fp = fp)))
        }
        assertEquals(PairingUriError.BadFingerprint, err("sounder://pair?v=1&h=1.2.3.4&p=1&c=ABCD2345"))
    }

    @Test
    fun `rejects broken percent-encoding`() {
        assertEquals(PairingUriError.BadEncoding, err(uri(n = "%ZZ")))
        assertEquals(PairingUriError.BadEncoding, err(uri(n = "abc%4")))
        assertEquals(PairingUriError.BadEncoding, err(uri(h = "10.0.0.1%")))
        assertEquals(PairingUriError.BadEncoding, err(uri(id = "%G1")))
    }

    @Test
    fun `percent helpers are inverse`() {
        val samples = listOf("", "plain", "a b+c", "ümlaut", "🎮🎧", "100%", "a,b&c=d?e#f")
        for (s in samples) assertEquals(s, PairingUri.percentDecode(PairingUri.percentEncode(s)))
        assertEquals("A-Z_a.z~09", PairingUri.percentEncode("A-Z_a.z~09"))
        assertEquals("%2B", PairingUri.percentEncode("+"))
    }
}
