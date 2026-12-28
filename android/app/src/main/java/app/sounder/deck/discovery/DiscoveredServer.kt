package app.sounder.deck.discovery

import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress

/**
 * A desktop found via mDNS (`_sounder._tcp`, docs/PROTOCOL.md §1). Discovery is a convenience: it only
 * prefills host/port for pairing and refreshes the addresses of already-paired servers.
 *
 * @property serviceName DNS-SD instance name.
 * @property name TXT `name`, falling back to the instance name.
 * @property serverId TXT `id`, if present.
 * @property proto TXT `proto`, if numeric.
 * @property fingerprintPrefix TXT `fp` (first 16 hex chars of the certificate SHA-256), display only.
 */
data class DiscoveredServer(
    val serviceName: String,
    val name: String,
    val serverId: String?,
    val hosts: List<String>,
    val port: Int,
    val proto: Int?,
    val fingerprintPrefix: String?,
)

/** Pure helpers turning resolved NSD data into [DiscoveredServer]s. */
object DiscoveryRecords {
    /** DNS-SD service type (NsdManager form, without `.local.`). */
    const val SERVICE_TYPE: String = "_sounder._tcp"

    /**
     * Build a [DiscoveredServer] from a resolved service. Returns null without a usable address or port.
     * TXT values are decoded as UTF-8; empty values count as absent.
     */
    fun fromResolved(
        serviceName: String,
        port: Int,
        addresses: List<InetAddress>,
        attributes: Map<String, ByteArray?>,
    ): DiscoveredServer? {
        if (port !in 1..65535) return null
        val hosts = usableHosts(addresses)
        if (hosts.isEmpty()) return null
        val txt = attributes.entries.associate { (k, v) -> k.lowercase() to v?.toString(Charsets.UTF_8)?.trim().orEmpty() }
        val fp = txt["fp"]?.lowercase()?.takeIf { s -> s.isNotEmpty() && s.all { it in '0'..'9' || it in 'a'..'f' } }
        return DiscoveredServer(
            serviceName = serviceName,
            name = txt["name"]?.takeIf { it.isNotEmpty() } ?: serviceName,
            serverId = txt["id"]?.takeIf { it.isNotEmpty() },
            hosts = hosts,
            port = port,
            proto = txt["proto"]?.toIntOrNull(),
            fingerprintPrefix = fp,
        )
    }

    /**
     * Literal addresses usable in a `wss://` URL: IPv4 first, then global IPv6. Link-local IPv6 needs a scope id
     * that URLs cannot carry, so it is skipped; loopback/any-local are skipped too.
     */
    fun usableHosts(addresses: List<InetAddress>): List<String> {
        val v4 = addresses.filterIsInstance<Inet4Address>()
            .filter { !it.isLoopbackAddress && !it.isAnyLocalAddress }
            .mapNotNull { it.hostAddress }
        val v6 = addresses.filterIsInstance<Inet6Address>()
            .filter { !it.isLinkLocalAddress && !it.isLoopbackAddress && !it.isAnyLocalAddress }
            .mapNotNull { it.hostAddress?.substringBefore('%') }
        return (v4 + v6).distinct()
    }

    /** Merge an update into the list keyed by [DiscoveredServer.serviceName] (sorted by name). */
    fun upsert(list: List<DiscoveredServer>, server: DiscoveredServer): List<DiscoveredServer> =
        (list.filterNot { it.serviceName == server.serviceName } + server).sortedBy { it.name.lowercase() }

    /** Remove the service named [serviceName]. */
    fun remove(list: List<DiscoveredServer>, serviceName: String): List<DiscoveredServer> =
        list.filterNot { it.serviceName == serviceName }
}
