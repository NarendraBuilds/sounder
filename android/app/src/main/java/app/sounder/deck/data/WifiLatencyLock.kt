package app.sounder.deck.data

import android.content.Context
import android.net.wifi.WifiManager
import android.os.Build
import app.sounder.deck.client.ConnectionStatus

/**
 * Keeps the Wi-Fi radio out of power save while the deck is in use. Without it a phone dozes between
 * packets and a tile press can take tens to hundreds of milliseconds to reach the PC.
 *
 * Android 10+ uses `WIFI_MODE_FULL_LOW_LATENCY`, which only takes effect while the app is in the
 * foreground with the screen on, and that is when the deck is used. Older releases fall back to
 * `WIFI_MODE_FULL_HIGH_PERF`. Holding either needs the `WAKE_LOCK` permission.
 */
class WifiLatencyLock(context: Context) {
    private val lock: WifiManager.WifiLock? = try {
        context.applicationContext.getSystemService(WifiManager::class.java)
            ?.createWifiLock(lockMode(Build.VERSION.SDK_INT), "sounder-deck")
            ?.apply { setReferenceCounted(false) }
    } catch (_: RuntimeException) {
        null
    }

    /** Acquire ([on]) or release the lock. Calling it again with the same value does nothing. */
    fun hold(on: Boolean) {
        val l = lock ?: return
        try {
            if (on && !l.isHeld) l.acquire() else if (!on && l.isHeld) l.release()
        } catch (_: RuntimeException) {
            // SecurityException or a radio-side failure: the deck still works, just with more latency.
        }
    }

    companion object {
        /** The lock mode for Android release [sdkInt]. */
        @Suppress("DEPRECATION")
        fun lockMode(sdkInt: Int): Int = if (sdkInt >= Build.VERSION_CODES.Q) {
            WifiManager.WIFI_MODE_FULL_LOW_LATENCY
        } else {
            WifiManager.WIFI_MODE_FULL_HIGH_PERF
        }

        /**
         * Whether the lock is wanted: the deck screen is open ([onDeck]) and the client is connected or trying
         * to connect. An idle or stopped client (re-pair, update, revoked prompt) sends nothing.
         */
        fun wanted(onDeck: Boolean, status: ConnectionStatus): Boolean =
            onDeck && status !is ConnectionStatus.Idle && status !is ConnectionStatus.Stopped
    }
}
