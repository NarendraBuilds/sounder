package app.sounder.deck.transport

import app.sounder.deck.security.CapturingTrustManager
import app.sounder.deck.security.FingerprintPinning
import java.io.IOException
import java.net.InetSocketAddress
import java.net.Socket
import javax.net.ssl.SSLSocket
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Outcome of probing a server's certificate. */
sealed interface ProbeResult {
    /** The server presented a certificate with this SHA-256 fingerprint (lowercase hex). */
    data class Fingerprint(val endpoint: Endpoint, val sha256: String) : ProbeResult

    /** No host answered with TLS. */
    data class Unreachable(val message: String) : ProbeResult
}

/** Learns a server's certificate fingerprint for trust-on-first-use (manual pairing without a QR). */
interface CertificateProbe {
    /** Try [endpoints] in order and return the fingerprint of the first one that completes a TLS hello. */
    suspend fun probe(endpoints: List<Endpoint>): ProbeResult
}

/**
 * [CertificateProbe] that opens a raw TLS connection with a [CapturingTrustManager]: it records the leaf
 * fingerprint and aborts the handshake, so nothing is ever sent to the unconfirmed server.
 */
class TlsCertificateProbe(
    private val timeoutMs: Int = 3_000,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : CertificateProbe {
    override suspend fun probe(endpoints: List<Endpoint>): ProbeResult = withContext(io) {
        var lastError = "no address to try"
        for (endpoint in endpoints) {
            when (val r = probeOne(endpoint)) {
                is ProbeResult.Fingerprint -> return@withContext r
                is ProbeResult.Unreachable -> lastError = "${endpoint.authority}: ${r.message}"
            }
        }
        ProbeResult.Unreachable(lastError)
    }

    private fun probeOne(endpoint: Endpoint): ProbeResult {
        val tm = CapturingTrustManager()
        val factory = FingerprintPinning.socketFactory(tm)
        try {
            Socket().use { raw ->
                raw.connect(InetSocketAddress(endpoint.host, endpoint.port), timeoutMs)
                raw.soTimeout = timeoutMs
                (factory.createSocket(raw, endpoint.host, endpoint.port, true) as SSLSocket).use { ssl ->
                    ssl.startHandshake()
                }
            }
        } catch (e: IOException) {
            tm.capturedFingerprint?.let { return ProbeResult.Fingerprint(endpoint, it) }
            return ProbeResult.Unreachable(e.message ?: e.javaClass.simpleName)
        } catch (e: IllegalArgumentException) {
            return ProbeResult.Unreachable(e.message ?: "invalid address")
        } catch (e: SecurityException) {
            return ProbeResult.Unreachable(e.message ?: "network access denied")
        }
        // The handshake cannot succeed with a capturing trust manager, but be explicit about it.
        return tm.capturedFingerprint?.let { ProbeResult.Fingerprint(endpoint, it) }
            ?: ProbeResult.Unreachable("TLS handshake did not present a certificate")
    }
}
