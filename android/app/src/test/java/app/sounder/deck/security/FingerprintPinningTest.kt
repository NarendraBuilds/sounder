package app.sounder.deck.security

import app.sounder.deck.TestData.OTHER_FP
import java.io.IOException
import java.security.cert.CertificateException
import javax.net.ssl.SSLHandshakeException
import okhttp3.tls.HeldCertificate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class FingerprintPinningTest {

    private val cert = HeldCertificate.Builder().commonName("Sounder").build().certificate
    private val fp = Fingerprint.sha256Hex(cert.encoded)

    private inline fun <reified E : Throwable> assertThrows(block: () -> Unit): E {
        try {
            block()
        } catch (e: Throwable) {
            if (e is E) return e
            throw AssertionError("expected ${E::class.simpleName}, got $e", e)
        }
        fail("expected ${E::class.simpleName}")
        throw AssertionError()
    }

    @Test
    fun `pinned trust manager accepts only the pinned leaf`() {
        val tm = PinnedTrustManager.forFingerprint(fp.uppercase().chunked(2).joinToString(":"))!!
        assertEquals(fp, tm.pin)
        tm.checkServerTrusted(arrayOf(cert), "ECDHE_ECDSA")
        tm.checkServerTrusted(arrayOf(cert), "ECDHE_ECDSA", null as java.net.Socket?)

        val wrong = PinnedTrustManager.forFingerprint(OTHER_FP)!!
        val e = assertThrows<PinMismatchException> { wrong.checkServerTrusted(arrayOf(cert), "ECDHE_ECDSA") }
        assertEquals(OTHER_FP, e.expected)
        assertEquals(fp, e.actual)
    }

    @Test
    fun `empty chains and client certificates are refused`() {
        val tm = PinnedTrustManager.forFingerprint(fp)!!
        assertThrows<CertificateException> { tm.checkServerTrusted(emptyArray(), "RSA") }
        assertThrows<CertificateException> { tm.checkServerTrusted(null, "RSA") }
        assertThrows<CertificateException> { tm.checkClientTrusted(arrayOf(cert), "RSA") }
        assertEquals(0, tm.acceptedIssuers.size)
    }

    @Test
    fun `invalid pins are rejected up front`() {
        assertNull(PinnedTrustManager.forFingerprint(""))
        assertNull(PinnedTrustManager.forFingerprint("abc"))
    }

    @Test
    fun `capturing trust manager records the fingerprint and aborts`() {
        val tm = CapturingTrustManager()
        assertNull(tm.capturedFingerprint)
        val e = assertThrows<FingerprintCapturedException> { tm.checkServerTrusted(arrayOf(cert), "RSA") }
        assertEquals(fp, e.fingerprint)
        assertEquals(fp, tm.capturedFingerprint)
    }

    @Test
    fun `pin mismatches are found anywhere in the cause chain`() {
        val mismatch = PinMismatchException("a", "b")
        val wrapped = IOException("outer", SSLHandshakeException("tls").apply { initCause(mismatch) })
        assertSame(mismatch, FingerprintPinning.findPinMismatch(wrapped))
        val suppressed = IOException("outer").apply { addSuppressed(mismatch) }
        assertSame(mismatch, FingerprintPinning.findPinMismatch(suppressed))
        assertNull(FingerprintPinning.findPinMismatch(IOException("plain")))
        assertNull(FingerprintPinning.findPinMismatch(null))
        val captured = FingerprintCapturedException("ff")
        assertSame(captured, FingerprintPinning.findCaptured(RuntimeException(captured)))
    }

    @Test
    fun `hostname verification is skipped and the factory builds`() {
        assertTrue(FingerprintPinning.pinnedHostnameVerifier.verify("10.0.0.1", null))
        assertNotNull(FingerprintPinning.socketFactory(PinnedTrustManager.forFingerprint(fp)!!))
    }
}
