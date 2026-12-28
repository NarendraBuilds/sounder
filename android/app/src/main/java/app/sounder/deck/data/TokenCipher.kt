package app.sounder.deck.data

import java.security.GeneralSecurityException
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Encrypts device tokens before they are written to DataStore. */
interface TokenCipher {
    /** Stored form of [plain]. Never throws. */
    fun seal(plain: String): String

    /** The token from its stored form, or null if it cannot be recovered (key lost, tampered, unknown format). */
    fun open(stored: String): String?
}

/**
 * AES-256-GCM token sealing with a key from [keyProvider] (the Android Keystore in the app, a plain key in tests).
 *
 * Stored format: `k1:` + base64(iv ‖ ciphertext ‖ tag). If no key is available (broken Keystore), tokens are
 * stored as `p1:` + base64(token), so pairing still works ("encrypted at rest when possible", PROTOCOL.md §3).
 */
class AesGcmTokenCipher(private val keyProvider: () -> SecretKey?) : TokenCipher {

    override fun seal(plain: String): String {
        val key = safeKey()
        if (key != null) {
            try {
                val cipher = Cipher.getInstance(TRANSFORMATION)
                cipher.init(Cipher.ENCRYPT_MODE, key) // provider picks a fresh random IV
                val iv = cipher.iv
                val ct = cipher.doFinal(plain.toByteArray(Charsets.UTF_8))
                if (iv != null && iv.size == IV_BYTES) {
                    return SEALED_PREFIX + b64e.encodeToString(iv + ct)
                }
            } catch (_: GeneralSecurityException) {
                // fall through to the plaintext fallback
            } catch (_: IllegalStateException) {
            } catch (_: IllegalArgumentException) {
            }
        }
        return PLAIN_PREFIX + b64e.encodeToString(plain.toByteArray(Charsets.UTF_8))
    }

    override fun open(stored: String): String? = when {
        stored.startsWith(SEALED_PREFIX) -> openSealed(stored.removePrefix(SEALED_PREFIX))
        stored.startsWith(PLAIN_PREFIX) -> decodeB64(stored.removePrefix(PLAIN_PREFIX))?.toString(Charsets.UTF_8)
        else -> null
    }

    private fun openSealed(body: String): String? {
        val bytes = decodeB64(body) ?: return null
        if (bytes.size <= IV_BYTES + TAG_BYTES) return null
        val key = safeKey() ?: return null
        return try {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BYTES * 8, bytes, 0, IV_BYTES))
            cipher.doFinal(bytes, IV_BYTES, bytes.size - IV_BYTES).toString(Charsets.UTF_8)
        } catch (_: GeneralSecurityException) {
            null
        } catch (_: IllegalStateException) {
            null
        } catch (_: IllegalArgumentException) {
            null
        }
    }

    private fun safeKey(): SecretKey? = try {
        keyProvider()
    } catch (_: GeneralSecurityException) {
        null
    } catch (_: RuntimeException) {
        null
    } catch (_: java.io.IOException) {
        null
    }

    private fun decodeB64(s: String): ByteArray? = try {
        b64d.decode(s)
    } catch (_: IllegalArgumentException) {
        null
    }

    /** Constants of the stored format. */
    companion object {
        /** `AES/GCM/NoPadding`. */
        const val TRANSFORMATION: String = "AES/GCM/NoPadding"

        /** Prefix of encrypted tokens. */
        const val SEALED_PREFIX: String = "k1:"

        /** Prefix of tokens stored without encryption (no key available). */
        const val PLAIN_PREFIX: String = "p1:"

        /** GCM IV length. */
        const val IV_BYTES: Int = 12

        /** GCM tag length. */
        const val TAG_BYTES: Int = 16

        private val b64e = Base64.getEncoder().withoutPadding()
        private val b64d = Base64.getDecoder()
    }
}
