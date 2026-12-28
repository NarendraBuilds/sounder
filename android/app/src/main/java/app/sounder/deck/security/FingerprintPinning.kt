package app.sounder.deck.security

import java.net.Socket
import java.security.SecureRandom
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import javax.net.ssl.HostnameVerifier
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLEngine
import javax.net.ssl.SSLSocketFactory
import javax.net.ssl.X509ExtendedTrustManager

/** Thrown when the server's leaf certificate does not match the pinned fingerprint. */
class PinMismatchException(
    /** Fingerprint we expected (lowercase hex). */
    val expected: String,
    /** Fingerprint the server presented (lowercase hex). */
    val actual: String,
) : CertificateException("certificate fingerprint mismatch: expected $expected, got $actual")

/** Thrown by [CapturingTrustManager] after it recorded the fingerprint, to abort the handshake. */
class FingerprintCapturedException(
    /** Fingerprint the server presented (lowercase hex). */
    val fingerprint: String,
) : CertificateException("certificate captured for confirmation: $fingerprint")

/**
 * Base for trust managers that look only at `SHA-256(leaf DER)`. Extends [X509ExtendedTrustManager]
 * so neither the JDK nor Conscrypt wraps it with extra CA/hostname checks. Client certificates are never trusted.
 */
abstract class LeafFingerprintTrustManager : X509ExtendedTrustManager() {
    /** Decide on the presented leaf fingerprint; throw a [CertificateException] to reject. */
    protected abstract fun checkLeaf(fingerprint: String)

    private fun checkChain(chain: Array<out X509Certificate>?) {
        val leaf = chain?.firstOrNull() ?: throw CertificateException("server sent no certificate")
        checkLeaf(Fingerprint.sha256Hex(leaf.encoded))
    }

    final override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) = checkChain(chain)

    final override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?, socket: Socket?) =
        checkChain(chain)

    final override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?, engine: SSLEngine?) =
        checkChain(chain)

    final override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?): Unit =
        throw CertificateException("client certificates are not accepted")

    final override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?, socket: Socket?): Unit =
        throw CertificateException("client certificates are not accepted")

    final override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?, engine: SSLEngine?): Unit =
        throw CertificateException("client certificates are not accepted")

    final override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
}

/**
 * Accepts exactly one server certificate: the one whose SHA-256 equals [pin].
 * Create with [forFingerprint], which validates the pin.
 */
class PinnedTrustManager private constructor(
    /** Normalized pin (lowercase hex). */
    val pin: String,
) : LeafFingerprintTrustManager() {
    override fun checkLeaf(fingerprint: String) {
        if (!Fingerprint.matches(pin, fingerprint)) throw PinMismatchException(pin, fingerprint)
    }

    companion object {
        /** A trust manager pinned to [fingerprint], or null if it is not a valid SHA-256 hex string. */
        fun forFingerprint(fingerprint: String): PinnedTrustManager? =
            Fingerprint.normalize(fingerprint)?.let { PinnedTrustManager(it) }
    }
}

/**
 * Trust-on-first-use helper: records the presented fingerprint and then **rejects** the handshake, so no
 * application data (like the pairing code) is ever sent before the user confirmed the fingerprint.
 */
class CapturingTrustManager : LeafFingerprintTrustManager() {
    @Volatile
    private var captured: String? = null

    /** The fingerprint seen during the last handshake, if any. */
    val capturedFingerprint: String? get() = captured

    override fun checkLeaf(fingerprint: String) {
        captured = fingerprint
        throw FingerprintCapturedException(fingerprint)
    }
}

/** TLS plumbing for certificate pinning. */
object FingerprintPinning {
    /**
     * Hostname verification is skipped: the certificate itself is pinned and LAN IPs change
     * (see docs/PROTOCOL.md §2). Only ever pair this with a [LeafFingerprintTrustManager].
     */
    val pinnedHostnameVerifier: HostnameVerifier = HostnameVerifier { _, _ -> true }

    /** An [SSLSocketFactory] (TLS 1.2+) whose only trust decision is [trustManager]. */
    fun socketFactory(trustManager: LeafFingerprintTrustManager): SSLSocketFactory {
        val ctx = SSLContext.getInstance("TLS")
        ctx.init(null, arrayOf(trustManager), SecureRandom())
        return ctx.socketFactory
    }

    /** Walk the cause chain for a pin mismatch (OkHttp wraps trust manager exceptions). */
    fun findPinMismatch(t: Throwable?): PinMismatchException? = findCause(t)

    /** Walk the cause chain for a captured fingerprint. */
    fun findCaptured(t: Throwable?): FingerprintCapturedException? = findCause(t)

    private inline fun <reified E : Throwable> findCause(t: Throwable?): E? {
        var cur = t
        var depth = 0
        while (cur != null && depth < 16) {
            if (cur is E) return cur
            for (s in cur.suppressed) if (s is E) return s
            cur = cur.cause
            depth++
        }
        return null
    }
}
