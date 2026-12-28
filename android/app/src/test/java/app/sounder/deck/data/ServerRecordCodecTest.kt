package app.sounder.deck.data

import app.sounder.deck.TestData
import javax.crypto.spec.SecretKeySpec
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class ServerRecordCodecTest {

    private val cipher = AesGcmTokenCipher { SecretKeySpec(ByteArray(32) { 1 }, "AES") }
    private val codec = ServerRecordCodec(cipher)

    /** A cipher whose key is gone: everything sealed before cannot be opened any more. */
    private val lostKeyCodec = ServerRecordCodec(AesGcmTokenCipher { SecretKeySpec(ByteArray(32) { 2 }, "AES") })

    private val a = TestData.creds(serverId = "srv_a", serverName = "Alpha", token = "tok_a")
    private val b = TestData.creds(serverId = "srv_b", serverName = "Beta", hosts = listOf("10.0.0.2", "pc.local"), token = "tok_b")

    @Test
    fun `credentials round trip with sealed tokens`() {
        val text = codec.encode(listOf(a, b))
        assertTrue(text, text.contains("\"tokenSealed\":\"k1:"))
        assertTrue("tokens are never written in clear", !text.contains("tok_a") && !text.contains("tok_b"))
        assertEquals(listOf(a, b), codec.decode(text))
    }

    @Test
    fun `unreadable input yields no servers`() {
        for (text in listOf(null, "", "   ", "not json", "{}", "[1,2]", "{\"serverId\":\"x\"}")) {
            assertEquals(text.toString(), emptyList<StoredServer>(), codec.parse(text))
        }
    }

    @Test
    fun `missing fields default, unknown keys are ignored, empty and duplicate ids are dropped`() {
        val text = """[
            {"serverId":"srv_a","serverName":"First","future":{"x":1}},
            {"serverId":""},
            {"serverName":"no id"},
            {"serverId":"srv_a","serverName":"Second"},
            {"serverId":"srv_c","port":null}
        ]"""
        val records = codec.parse(text)
        assertEquals(listOf("srv_a", "srv_c"), records.map { it.serverId })
        assertEquals("First", records[0].serverName)
        assertEquals(StoredServer(serverId = "srv_c"), records[1])
        val creds = codec.decode(text)
        assertEquals("", creds[0].token)
        assertTrue(!creds[0].hasToken)
    }

    @Test
    fun `tokens that cannot be unsealed become empty`() {
        val text = codec.encode(listOf(a))
        val decoded = lostKeyCodec.decode(text).single()
        assertEquals("", decoded.token)
        assertEquals(a.copy(token = ""), decoded)
    }

    @Test
    fun `empty tokens are stored empty`() {
        val record = codec.toRecord(a.copy(token = ""))
        assertEquals("", record.sealedToken)
        assertEquals("", codec.toCredentials(record).token)
    }

    @Test
    fun `upsert inserts new servers at the front`() {
        val records = listOf(codec.toRecord(a))
        val next = codec.upsert(records, b)
        assertEquals(listOf("srv_b", "srv_a"), next.map { it.serverId })
        assertEquals(b, codec.toCredentials(next[0]))
    }

    @Test
    fun `upsert keeps the sealed token when only metadata changes`() {
        val records = listOf(codec.toRecord(a), codec.toRecord(b))
        val renamed = b.copy(serverName = "Beta 2", hosts = listOf("10.0.0.9"))
        val next = codec.upsert(records, renamed)
        assertEquals(listOf("srv_a", "srv_b"), next.map { it.serverId })
        assertEquals("sealed token kept byte-for-byte", records[1].sealedToken, next[1].sealedToken)
        assertEquals(renamed, codec.toCredentials(next[1]))
        assertSame("untouched records are kept", records[0], next[0])
    }

    @Test
    fun `upsert with identical credentials returns the same list`() {
        val records = listOf(codec.toRecord(a), codec.toRecord(b))
        assertSame(records, codec.upsert(records, a))
    }

    @Test
    fun `upsert reseals a new token or device`() {
        val records = listOf(codec.toRecord(a))
        val newToken = codec.upsert(records, a.copy(token = "tok_new"))
        assertNotEquals(records[0].sealedToken, newToken[0].sealedToken)
        assertEquals("tok_new", codec.toCredentials(newToken[0]).token)

        val newDevice = codec.upsert(records, a.copy(deviceId = "d_2"))
        assertNotEquals(records[0].sealedToken, newDevice[0].sealedToken)
        assertEquals(a.copy(deviceId = "d_2"), codec.toCredentials(newDevice[0]))
    }

    @Test
    fun `upsert of a record whose token was lost stores the new token`() {
        val records = lostKeyCodec.parse(codec.encode(listOf(a)))
        val next = lostKeyCodec.upsert(records, a.copy(token = "tok_repaired"))
        assertEquals("tok_repaired", lostKeyCodec.toCredentials(next[0]).token)
    }

    @Test
    fun `remove drops only the given server`() {
        val records = listOf(codec.toRecord(a), codec.toRecord(b))
        assertEquals(listOf("srv_a"), ServerRecordCodec.remove(records, "srv_b").map { it.serverId })
        assertEquals(records, ServerRecordCodec.remove(records, "srv_missing"))
    }

    @Test
    fun `addHost appends new addresses and caps the list`() {
        val records = listOf(codec.toRecord(a), codec.toRecord(b))
        val next = ServerRecordCodec.addHost(records, "srv_a", "10.0.0.50")
        assertEquals(listOf("192.168.1.10", "10.0.0.50"), next[0].hosts)
        assertSame(records[1], next[1])
        assertEquals(records[0].sealedToken, next[0].sealedToken)

        assertSame("known host", records, ServerRecordCodec.addHost(records, "srv_a", "192.168.1.10"))
        assertSame("blank host", records, ServerRecordCodec.addHost(records, "srv_a", "  "))
        assertSame("unknown server", records, ServerRecordCodec.addHost(records, "srv_x", "10.0.0.1"))

        val full = listOf(codec.toRecord(a.copy(hosts = (1..ServerRecordCodec.MAX_HOSTS).map { "10.0.0.$it" })))
        val capped = ServerRecordCodec.addHost(full, "srv_a", "10.0.1.1").single().hosts
        assertEquals(ServerRecordCodec.MAX_HOSTS, capped.size)
        assertEquals("10.0.0.1", capped.first())
        assertEquals("the newest address replaces the last known one", "10.0.1.1", capped.last())
    }
}
