package app.sounder.deck.data

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyStore
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey

/**
 * The AES-256-GCM key that seals device tokens, created once in the Android Keystore (non-exportable,
 * not tied to user authentication so reconnects work from the background).
 */
object KeystoreKeys {
    private const val PROVIDER = "AndroidKeyStore"
    private const val ALIAS = "sounder_deck_token_v1"

    @Volatile
    private var cached: SecretKey? = null

    /** Load or create the token key. Throws Keystore exceptions; [AesGcmTokenCipher] handles them. */
    @Synchronized
    fun tokenKey(): SecretKey {
        cached?.let { return it }
        val ks = KeyStore.getInstance(PROVIDER).apply { load(null) }
        val existing = (ks.getEntry(ALIAS, null) as? KeyStore.SecretKeyEntry)?.secretKey
        val key = existing ?: KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER).run {
            init(
                KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .setRandomizedEncryptionRequired(true)
                    .build(),
            )
            generateKey()
        }
        cached = key
        return key
    }

    /** Token cipher backed by the Keystore key. */
    fun tokenCipher(): TokenCipher = AesGcmTokenCipher(::tokenKey)
}
