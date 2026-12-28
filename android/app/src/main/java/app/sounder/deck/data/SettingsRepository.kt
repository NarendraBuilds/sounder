package app.sounder.deck.data

import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.emptyPreferences
import androidx.datastore.preferences.core.intPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import app.sounder.deck.client.CredentialSink
import app.sounder.deck.client.ServerCredentials
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map

/** UI preferences. */
data class DeckPrefs(
    /** Tile columns on a phone in portrait (2–6); wider screens scale up from this. */
    val columns: Int = DEFAULT_COLUMNS,
    val keepScreenOn: Boolean = false,
    val lockLandscape: Boolean = false,
    val amoledBlack: Boolean = false,
    val haptics: Boolean = true,
    /** Server to auto-connect to on launch. */
    val lastServerId: String? = null,
) {
    /** Limits for [columns]. */
    companion object {
        /** Minimum configurable columns. */
        const val MIN_COLUMNS: Int = 2

        /** Maximum configurable columns. */
        const val MAX_COLUMNS: Int = 6

        /** Default columns. */
        const val DEFAULT_COLUMNS: Int = 4
    }
}

/**
 * Saved servers and UI preferences in a Preferences DataStore. Device tokens are sealed with [cipher]
 * (Android Keystore AES-GCM in the app). Also the [CredentialSink] of the deck client.
 */
class SettingsRepository(
    private val store: DataStore<Preferences>,
    cipher: TokenCipher,
) : CredentialSink {
    private val codec = ServerRecordCodec(cipher)

    private val data: Flow<Preferences> = store.data.catch { e ->
        if (e is java.io.IOException) emit(emptyPreferences()) else throw e
    }

    /** Paired servers, most recently paired first. Unsealing (Keystore) runs on [Dispatchers.Default]. */
    val servers: Flow<List<ServerCredentials>> =
        data.map { it[KEY_SERVERS] }.distinctUntilChanged().map { codec.decode(it) }.flowOn(Dispatchers.Default)

    /** UI preferences. */
    val prefs: Flow<DeckPrefs> = data.map { p ->
        DeckPrefs(
            columns = (p[KEY_COLUMNS] ?: DeckPrefs.DEFAULT_COLUMNS).coerceIn(DeckPrefs.MIN_COLUMNS, DeckPrefs.MAX_COLUMNS),
            keepScreenOn = p[KEY_KEEP_SCREEN_ON] ?: false,
            lockLandscape = p[KEY_LOCK_LANDSCAPE] ?: false,
            amoledBlack = p[KEY_AMOLED] ?: false,
            haptics = p[KEY_HAPTICS] ?: true,
            lastServerId = p[KEY_LAST_SERVER]?.takeIf { it.isNotEmpty() },
        )
    }.distinctUntilChanged()

    /** Current servers (one-shot). */
    suspend fun currentServers(): List<ServerCredentials> = servers.first()

    /** Insert or replace [credentials] by server id. */
    override suspend fun save(credentials: ServerCredentials) {
        editServers { codec.upsert(it, credentials) }
    }

    /** Forget [serverId] (revoked or removed by the user). */
    override suspend fun forget(serverId: String) {
        store.edit { p ->
            val list = codec.parse(p[KEY_SERVERS])
            p[KEY_SERVERS] = codec.render(ServerRecordCodec.remove(list, serverId))
            if (p[KEY_LAST_SERVER] == serverId) p.remove(KEY_LAST_SERVER)
        }
    }

    /** Remember an extra address for a paired server (seen via discovery). */
    suspend fun addHost(serverId: String, host: String) {
        editServers { ServerRecordCodec.addHost(it, serverId, host) }
    }

    /** Set the portrait column count (clamped to 2–6). */
    suspend fun setColumns(columns: Int) {
        store.edit { it[KEY_COLUMNS] = columns.coerceIn(DeckPrefs.MIN_COLUMNS, DeckPrefs.MAX_COLUMNS) }
    }

    /** Keep the screen on while the deck is visible. */
    suspend fun setKeepScreenOn(on: Boolean) {
        store.edit { it[KEY_KEEP_SCREEN_ON] = on }
    }

    /** Lock the deck to landscape (phone on a stand). */
    suspend fun setLockLandscape(on: Boolean) {
        store.edit { it[KEY_LOCK_LANDSCAPE] = on }
    }

    /** Pure black background. */
    suspend fun setAmoledBlack(on: Boolean) {
        store.edit { it[KEY_AMOLED] = on }
    }

    /** Haptic feedback on tile taps. */
    suspend fun setHaptics(on: Boolean) {
        store.edit { it[KEY_HAPTICS] = on }
    }

    /** Server to auto-connect to (null clears). */
    suspend fun setLastServer(serverId: String?) {
        store.edit { if (serverId.isNullOrEmpty()) it.remove(KEY_LAST_SERVER) else it[KEY_LAST_SERVER] = serverId }
    }

    private suspend fun editServers(transform: (List<StoredServer>) -> List<StoredServer>) {
        store.edit { p ->
            val list = codec.parse(p[KEY_SERVERS])
            val next = transform(list)
            if (next != list) p[KEY_SERVERS] = codec.render(next)
        }
    }

    private companion object {
        val KEY_SERVERS = stringPreferencesKey("servers_v1")
        val KEY_COLUMNS = intPreferencesKey("columns")
        val KEY_KEEP_SCREEN_ON = booleanPreferencesKey("keep_screen_on")
        val KEY_LOCK_LANDSCAPE = booleanPreferencesKey("lock_landscape")
        val KEY_AMOLED = booleanPreferencesKey("amoled_black")
        val KEY_HAPTICS = booleanPreferencesKey("haptics")
        val KEY_LAST_SERVER = stringPreferencesKey("last_server_id")
    }
}
