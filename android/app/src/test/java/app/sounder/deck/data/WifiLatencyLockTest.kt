package app.sounder.deck.data

import android.net.wifi.WifiManager
import app.sounder.deck.client.ConnectionStatus
import app.sounder.deck.client.StopReason
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WifiLatencyLockTest {

    @Test
    fun `low latency mode from Android 10, high perf before`() {
        assertEquals(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, WifiLatencyLock.lockMode(29))
        assertEquals(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, WifiLatencyLock.lockMode(37))
        @Suppress("DEPRECATION")
        val highPerf = WifiManager.WIFI_MODE_FULL_HIGH_PERF
        assertEquals(highPerf, WifiLatencyLock.lockMode(28))
        assertEquals(highPerf, WifiLatencyLock.lockMode(26))
    }

    @Test
    fun `held while the deck is open and connecting or connected`() {
        val live = listOf(
            ConnectionStatus.Connecting("192.168.1.42", 0),
            ConnectionStatus.Authenticating("192.168.1.42", pairing = false),
            ConnectionStatus.Connected("192.168.1.42", "PC", rttMs = 12),
            ConnectionStatus.WaitingToReconnect(1, 1_000, null),
        )
        for (s in live) {
            assertTrue("$s on the deck", WifiLatencyLock.wanted(onDeck = true, status = s))
            assertFalse("$s off the deck", WifiLatencyLock.wanted(onDeck = false, status = s))
        }
        assertFalse(WifiLatencyLock.wanted(onDeck = true, status = ConnectionStatus.Idle))
        for (reason in listOf(StopReason.NeedsPairing, StopReason.Revoked, StopReason.UpdateRequired, StopReason.Unreachable("timeout"))) {
            assertFalse("stopped: $reason", WifiLatencyLock.wanted(onDeck = true, status = ConnectionStatus.Stopped(reason)))
        }
    }
}
