package app.sounder.deck.discovery

import java.net.InetAddress
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DiscoveryRecordsTest {

    /** Literal addresses only, so no DNS lookups happen. */
    private fun ip(literal: String): InetAddress = InetAddress.getByName(literal)

    private fun txt(vararg pairs: Pair<String, String?>): Map<String, ByteArray?> =
        pairs.associate { (k, v) -> k to v?.toByteArray(Charsets.UTF_8) }

    @Test
    fun `usable hosts prefer IPv4 and skip link-local, loopback and wildcard addresses`() {
        val hosts = DiscoveryRecords.usableHosts(
            listOf(
                ip("fe80::1"),
                ip("2001:db8::5"),
                ip("127.0.0.1"),
                ip("::1"),
                ip("0.0.0.0"),
                ip("192.168.1.10"),
                ip("192.168.1.10"),
                ip("10.0.0.5"),
            ),
        )
        assertEquals(listOf("192.168.1.10", "10.0.0.5", "2001:db8:0:0:0:0:0:5"), hosts)
        assertEquals(emptyList<String>(), DiscoveryRecords.usableHosts(emptyList()))
    }

    @Test
    fun `resolved services carry the TXT record`() {
        val server = DiscoveryRecords.fromResolved(
            serviceName = "Sounder (GAMING-RIG)",
            port = 47820,
            addresses = listOf(ip("192.168.1.10")),
            attributes = txt("ID" to "srv_1a2b", "Name" to " Gaming Rig ", "proto" to "1", "fp" to "0123456789ABCDEF"),
        )
        assertEquals(
            DiscoveredServer(
                serviceName = "Sounder (GAMING-RIG)",
                name = "Gaming Rig",
                serverId = "srv_1a2b",
                hosts = listOf("192.168.1.10"),
                port = 47820,
                proto = 1,
                fingerprintPrefix = "0123456789abcdef",
            ),
            server,
        )
    }

    @Test
    fun `missing or junk TXT values fall back`() {
        val server = DiscoveryRecords.fromResolved(
            serviceName = "Sounder",
            port = 1,
            addresses = listOf(ip("10.0.0.1")),
            attributes = txt("name" to "", "id" to null, "proto" to "v1", "fp" to "xyz"),
        )!!
        assertEquals("Sounder", server.name)
        assertNull(server.serverId)
        assertNull(server.proto)
        assertNull(server.fingerprintPrefix)
        assertEquals("Sounder", DiscoveryRecords.fromResolved("Sounder", 1, listOf(ip("10.0.0.1")), emptyMap())!!.name)
    }

    @Test
    fun `services without a usable address or port are dropped`() {
        assertNull(DiscoveryRecords.fromResolved("s", 0, listOf(ip("10.0.0.1")), emptyMap()))
        assertNull(DiscoveryRecords.fromResolved("s", 65536, listOf(ip("10.0.0.1")), emptyMap()))
        assertNull(DiscoveryRecords.fromResolved("s", 47820, listOf(ip("fe80::1"), ip("127.0.0.1")), emptyMap()))
    }

    @Test
    fun `upsert replaces by service name and sorts by display name`() {
        fun s(service: String, name: String, host: String = "10.0.0.1") =
            DiscoveredServer(service, name, null, listOf(host), 47820, 1, null)
        var list = emptyList<DiscoveredServer>()
        list = DiscoveryRecords.upsert(list, s("b", "beta"))
        list = DiscoveryRecords.upsert(list, s("a", "Alpha"))
        list = DiscoveryRecords.upsert(list, s("b", "beta", host = "10.0.0.2"))
        assertEquals(listOf("a", "b"), list.map { it.serviceName })
        assertEquals(listOf("10.0.0.2"), list[1].hosts)
        assertEquals(listOf("b"), DiscoveryRecords.remove(list, "a").map { it.serviceName })
        assertEquals(list, DiscoveryRecords.remove(list, "missing"))
    }
}
