package app.sounder.deck.data

import app.sounder.deck.client.ServerCredentials
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json

/** On-disk form of one paired server; the token is sealed with a [TokenCipher]. */
@Serializable
data class StoredServer(
    /** Defaults to "" so one damaged record is dropped by [ServerRecordCodec.parse] instead of failing the list. */
    val serverId: String = "",
    val serverName: String = "",
    val hosts: List<String> = emptyList(),
    val port: Int = 0,
    val fingerprint: String = "",
    val deviceId: String = "",
    @SerialName("tokenSealed") val sealedToken: String = "",
    val pairedAtMs: Long = 0,
)

/**
 * JSON list of [StoredServer]s plus sealing/unsealing of tokens. Pure; never throws.
 *
 * Edits work on records so that the sealed tokens of untouched servers are kept byte-for-byte, even when
 * they cannot be unsealed right now.
 */
class ServerRecordCodec(private val cipher: TokenCipher) {
    private val json = Json {
        ignoreUnknownKeys = true
        coerceInputValues = true
        encodeDefaults = true
    }

    /** Parse the stored list; unreadable input yields an empty list. Duplicate / empty ids are dropped. */
    fun parse(text: String?): List<StoredServer> {
        if (text.isNullOrBlank()) return emptyList()
        val records = try {
            json.decodeFromString<List<StoredServer>>(text)
        } catch (_: SerializationException) {
            return emptyList()
        } catch (_: IllegalArgumentException) {
            return emptyList()
        }
        return records.filter { it.serverId.isNotEmpty() }.distinctBy { it.serverId }
    }

    /** Serialize [records]. */
    fun render(records: List<StoredServer>): String = json.encodeToString(records)

    /** Parse and unseal; tokens that cannot be unsealed become "" (the user must pair again). */
    fun decode(text: String?): List<ServerCredentials> = parse(text).map(::toCredentials)

    /** Seal and serialize. */
    fun encode(servers: List<ServerCredentials>): String = render(servers.map(::toRecord))

    /** Unseal one record. */
    fun toCredentials(r: StoredServer): ServerCredentials = ServerCredentials(
        serverId = r.serverId,
        serverName = r.serverName,
        hosts = r.hosts,
        port = r.port,
        fingerprint = r.fingerprint,
        deviceId = r.deviceId,
        token = if (r.sealedToken.isEmpty()) "" else cipher.open(r.sealedToken).orEmpty(),
        pairedAtMs = r.pairedAtMs,
    )

    /** Seal one server. */
    fun toRecord(c: ServerCredentials): StoredServer = StoredServer(
        serverId = c.serverId,
        serverName = c.serverName,
        hosts = c.hosts,
        port = c.port,
        fingerprint = c.fingerprint,
        deviceId = c.deviceId,
        sealedToken = if (c.token.isEmpty()) "" else cipher.seal(c.token),
        pairedAtMs = c.pairedAtMs,
    )

    /**
     * Replace [creds] in place by server id, or insert it at the front if it is new. If the token did not change
     * the existing sealed token is kept (no needless re-encryption).
     */
    fun upsert(records: List<StoredServer>, creds: ServerCredentials): List<StoredServer> {
        val idx = records.indexOfFirst { it.serverId == creds.serverId }
        if (idx < 0) return listOf(toRecord(creds)) + records
        val old = records[idx]
        val sameToken = old.deviceId == creds.deviceId && toCredentials(old).token == creds.token
        val rec = if (sameToken) {
            toRecord(creds.copy(token = "")).copy(sealedToken = old.sealedToken)
        } else {
            toRecord(creds)
        }
        return if (rec == old) records else records.toMutableList().also { it[idx] = rec }
    }

    /** Pure list helpers that need no cipher. */
    companion object {
        /** Remove [serverId]. */
        fun remove(records: List<StoredServer>, serverId: String): List<StoredServer> =
            records.filterNot { it.serverId == serverId }

        /**
         * Remember [host] as an extra address of [serverId] (e.g. found via mDNS after a DHCP change), appended
         * after the known hosts. Returns [records] unchanged if nothing changes.
         */
        fun addHost(records: List<StoredServer>, serverId: String, host: String): List<StoredServer> {
            if (host.isBlank()) return records
            var changed = false
            val next = records.map { r ->
                if (r.serverId == serverId && host !in r.hosts) {
                    changed = true
                    r.copy(hosts = if (r.hosts.size < MAX_HOSTS) r.hosts + host else r.hosts.take(MAX_HOSTS - 1) + host)
                } else {
                    r
                }
            }
            return if (changed) next else records
        }

        /** Hosts kept per server. */
        const val MAX_HOSTS: Int = 8
    }
}
