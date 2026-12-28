package app.sounder.deck.ui.components

import android.os.Build
import android.view.HapticFeedbackConstants
import android.view.View
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import app.sounder.deck.R
import app.sounder.deck.client.ConnectionStatus
import app.sounder.deck.ui.theme.OkGreen
import app.sounder.deck.ui.theme.PanicRed
import app.sounder.deck.ui.theme.WarnAmber
import java.util.Locale

/** Haptic feedback helpers bound to the current view (no VIBRATE permission needed for these). */
class Haptics(private val view: View, private val enabled: Boolean) {
    /** Light tick for a tile tap. */
    fun tap() {
        if (enabled) view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
    }

    /** Long-press confirmation. */
    fun longPress() {
        if (enabled) view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
    }

    /** Rejection buzz (rate limited). Always played: it carries information. */
    fun reject() {
        val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            HapticFeedbackConstants.REJECT
        } else {
            HapticFeedbackConstants.LONG_PRESS
        }
        view.performHapticFeedback(type)
    }
}

/** [Haptics] for the current view. */
@Composable
fun rememberHaptics(enabled: Boolean): Haptics {
    val view = LocalView.current
    return remember(view, enabled) { Haptics(view, enabled) }
}

/** Short status text for the top bar. */
@Composable
fun statusText(status: ConnectionStatus): String = when (status) {
    ConnectionStatus.Idle -> stringResource(R.string.status_idle)
    is ConnectionStatus.Connecting -> stringResource(R.string.status_connecting, status.host)
    is ConnectionStatus.Authenticating ->
        stringResource(if (status.pairing) R.string.status_pairing else R.string.status_authenticating)
    is ConnectionStatus.Connected ->
        status.rttMs?.let { stringResource(R.string.status_connected_rtt, it.toInt()) }
            ?: stringResource(R.string.status_connected)
    is ConnectionStatus.WaitingToReconnect ->
        stringResource(R.string.status_reconnecting, String.format(Locale.getDefault(), "%.1f", status.delayMs / 1000f))
    is ConnectionStatus.Stopped -> stringResource(R.string.status_stopped)
}

/** Status dot color. */
fun statusColor(status: ConnectionStatus): Color = when (status) {
    is ConnectionStatus.Connected -> OkGreen
    is ConnectionStatus.Stopped -> PanicRed
    ConnectionStatus.Idle -> Color.Gray
    else -> WarnAmber
}
