package app.sounder.deck.data

import java.util.Base64
import javax.crypto.SecretKey
import javax.crypto.spec.SecretKeySpec
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TokenCipherTest {

    private val key: SecretKey = SecretKeySpec(ByteArray(32) { it.toByte() }, "AES")
    private val otherKey: SecretKey = SecretKeySpec(ByteArray(32) { (it * 7 + 3).toByte() }, "AES")
    private val cipher = AesGcmTokenCipher { key }

    @Test
    fun `tokens are sealed with AES-GCM and open again`() {
        val token = "tok_9f8e7d6c5b4a-ünïcode"
        val sealed = cipher.seal(token)
        assertTrue(sealed, sealed.startsWith(AesGcmTokenCipher.SEALED_PREFIX))
        assertTrue("the plaintext must not be visible", !sealed.contains("tok_9f8e"))
        assertEquals(token, cipher.open(sealed))
        val body = Base64.getDecoder().decode(sealed.removePrefix(AesGcmTokenCipher.SEALED_PREFIX))
        assertEquals(
            AesGcmTokenCipher.IV_BYTES + token.toByteArray(Charsets.UTF_8).size + AesGcmTokenCipher.TAG_BYTES,
            body.size,
        )
    }

    @Test
    fun `every seal uses a fresh IV`() {
        val a = cipher.seal("same")
        val b = cipher.seal("same")
        assertNotEquals(a, b)
        assertEquals("same", cipher.open(a))
        assertEquals("same", cipher.open(b))
    }

    @Test
    fun `without a key tokens are stored with the plain prefix`() {
        val noKey = AesGcmTokenCipher { null }
        val stored = noKey.seal("tok")
        assertTrue(stored, stored.startsWith(AesGcmTokenCipher.PLAIN_PREFIX))
        assertEquals("tok", noKey.open(stored))
        assertEquals("plain-stored tokens open with any cipher", "tok", cipher.open(stored))
    }

    @Test
    fun `a failing key provider falls back instead of throwing`() {
        val broken = AesGcmTokenCipher { throw IllegalStateException("keystore unavailable") }
        val stored = broken.seal("tok")
        assertTrue(stored.startsWith(AesGcmTokenCipher.PLAIN_PREFIX))
        assertEquals("tok", broken.open(stored))
        assertNull("sealed tokens cannot be opened without the key", broken.open(cipher.seal("tok")))
    }

    @Test
    fun `tampered or foreign ciphertexts are rejected`() {
        val sealed = cipher.seal("secret")
        val bytes = Base64.getDecoder().decode(sealed.removePrefix(AesGcmTokenCipher.SEALED_PREFIX))
        bytes[bytes.size - 1] = (bytes[bytes.size - 1].toInt() xor 1).toByte()
        val tampered = AesGcmTokenCipher.SEALED_PREFIX + Base64.getEncoder().withoutPadding().encodeToString(bytes)
        assertNull(cipher.open(tampered))
        assertNull("another key cannot open it", AesGcmTokenCipher { otherKey }.open(sealed))
    }

    @Test
    fun `unknown or broken stored forms open to null`() {
        assertNull(cipher.open(""))
        assertNull(cipher.open("tok"))
        assertNull(cipher.open("k2:abcd"))
        assertNull("too short to hold iv and tag", cipher.open(AesGcmTokenCipher.SEALED_PREFIX + "AAAA"))
        assertNull(cipher.open(AesGcmTokenCipher.SEALED_PREFIX + "!!!not base64!!!"))
        assertNull(cipher.open(AesGcmTokenCipher.PLAIN_PREFIX + "%%%"))
    }
}
