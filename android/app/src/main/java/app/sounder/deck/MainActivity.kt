package app.sounder.deck

import android.content.Intent
import android.content.pm.ActivityInfo
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import app.sounder.deck.data.WifiLatencyLock
import app.sounder.deck.pairing.PairingUri
import app.sounder.deck.ui.DeckApp
import app.sounder.deck.ui.DeckViewModel
import app.sounder.deck.ui.Screen
import app.sounder.deck.ui.theme.SounderDeckTheme
import androidx.compose.runtime.getValue
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch

/**
 * Single activity hosting the Compose UI.
 *
 * Handles `sounder://pair?...` deep links, connects while started and disconnects while stopped, and applies
 * the deck's keep-screen-on and landscape-lock preferences while the deck is shown. While started with the deck
 * open and connecting or connected, it also holds the low-latency Wi-Fi lock.
 */
class MainActivity : ComponentActivity() {
    private val vm: DeckViewModel by viewModels { DeckViewModel.Factory }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState == null) handleLink(intent)

        setContent {
            val prefs by vm.prefs.collectAsStateWithLifecycle()
            SounderDeckTheme(amoledBlack = prefs.amoledBlack) {
                DeckApp(vm)
            }
        }

        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                combine(vm.screen, vm.prefs) { screen, prefs ->
                    val onDeck = screen == Screen.Deck
                    (onDeck && prefs.keepScreenOn) to (onDeck && prefs.lockLandscape)
                }.distinctUntilChanged().collect { (keepOn, landscape) ->
                    if (keepOn) {
                        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                    } else {
                        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                    }
                    requestedOrientation = if (landscape) {
                        ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                    } else {
                        ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                    }
                }
            }
        }

        val wifiLock = (application as SounderDeckApp).container.wifiLock
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                try {
                    combine(vm.screen, vm.status) { screen, status -> WifiLatencyLock.wanted(screen == Screen.Deck, status) }
                        .distinctUntilChanged()
                        .collect(wifiLock::hold)
                } finally {
                    wifiLock.hold(false)
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleLink(intent)
    }

    override fun onStart() {
        super.onStart()
        vm.onForeground()
    }

    override fun onStop() {
        super.onStop()
        // Rotation is handled in-place (configChanges), so a stop here really means the app left the screen.
        if (!isChangingConfigurations) vm.onBackground()
    }

    private fun handleLink(intent: Intent?) {
        val data = intent?.dataString ?: return
        if (intent.action == Intent.ACTION_VIEW && PairingUri.looksLikePairingUri(data)) vm.onPairingLink(data)
    }
}
