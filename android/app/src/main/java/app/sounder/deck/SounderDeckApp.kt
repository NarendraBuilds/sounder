package app.sounder.deck

import android.app.Application
import android.os.Build
import android.provider.Settings
import android.util.Log
import androidx.datastore.preferences.core.PreferenceDataStoreFactory
import androidx.datastore.preferences.preferencesDataStoreFile
import app.sounder.deck.audio.PreviewPlayer
import app.sounder.deck.client.ClientIdentity
import app.sounder.deck.client.DeckClient
import app.sounder.deck.client.DefaultDeckClient
import app.sounder.deck.data.KeystoreKeys
import app.sounder.deck.data.NetworkMonitor
import app.sounder.deck.data.SettingsRepository
import app.sounder.deck.data.WifiLatencyLock
import app.sounder.deck.discovery.NsdDiscovery
import app.sounder.deck.transport.CertificateProbe
import app.sounder.deck.transport.OkHttpDeckTransport
import app.sounder.deck.transport.TlsCertificateProbe
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

/** Application: owns the [AppContainer] (manual dependency injection). */
class SounderDeckApp : Application() {
    /** Process-wide dependencies. */
    lateinit var container: AppContainer
        private set

    override fun onCreate() {
        super.onCreate()
        container = AppContainer(this)
    }
}

/** Process-wide singletons shared by the activity and view model. */
class AppContainer(app: Application) {
    /** Scope for the client actor and persistence; lives as long as the process. */
    val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    /** Settings and saved servers. */
    val settings: SettingsRepository = SettingsRepository(
        PreferenceDataStoreFactory.create(
            scope = CoroutineScope(SupervisorJob() + Dispatchers.IO),
            produceFile = { app.preferencesDataStoreFile("sounder_deck") },
        ),
        KeystoreKeys.tokenCipher(),
    )

    /** How the phone introduces itself when pairing. */
    val identity: ClientIdentity = ClientIdentity(
        deviceName = deviceName(app),
        platform = "android ${Build.VERSION.RELEASE}",
        appVersion = BuildConfig.VERSION_NAME,
    )

    /** The deck connection. */
    val client: DeckClient = DefaultDeckClient(
        transport = OkHttpDeckTransport(),
        scope = scope,
        identity = identity,
        sink = settings,
        log = { if (BuildConfig.DEBUG) Log.d(TAG, it) },
    )

    /** TOFU certificate probe for manual pairing. */
    val probe: CertificateProbe = TlsCertificateProbe()

    /** mDNS discovery. */
    val discovery: NsdDiscovery = NsdDiscovery(app)

    /** Default network changes. */
    val network: NetworkMonitor = NetworkMonitor(app)

    /** Low-latency Wi-Fi while the deck is open. */
    val wifiLock: WifiLatencyLock = WifiLatencyLock(app)

    /** "Preview on phone" playback. */
    val preview: PreviewPlayer = PreviewPlayer(app)

    private companion object {
        const val TAG = "SounderDeck"

        fun deviceName(app: Application): String {
            val name = try {
                Settings.Global.getString(app.contentResolver, Settings.Global.DEVICE_NAME)
            } catch (_: SecurityException) {
                null
            }
            if (!name.isNullOrBlank()) return name.take(64)
            val model = Build.MODEL.orEmpty()
            val maker = Build.MANUFACTURER.orEmpty()
            val full = if (model.startsWith(maker, ignoreCase = true)) model else "$maker $model"
            return full.trim().ifEmpty { "Android" }.take(64)
        }
    }
}
