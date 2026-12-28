package app.sounder.deck.ui.deck

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.sounder.deck.R
import app.sounder.deck.client.ConnectionStatus
import app.sounder.deck.client.StopReason
import app.sounder.deck.ui.components.Messages
import app.sounder.deck.ui.components.statusText

/** Slim banner while the deck is not connected (connecting / reconnecting), with "Retry now". */
@Composable
fun ConnectionBanner(status: ConnectionStatus, onRetryNow: () -> Unit, modifier: Modifier = Modifier) {
    if (status is ConnectionStatus.Connected || status is ConnectionStatus.Stopped) return
    Surface(color = MaterialTheme.colorScheme.secondaryContainer, modifier = modifier.fillMaxWidth()) {
        Row(
            Modifier
                .padding(horizontal = 12.dp, vertical = 4.dp)
                .semantics { liveRegion = LiveRegionMode.Polite },
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.Start,
        ) {
            CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 2.dp)
            Spacer(Modifier.width(10.dp))
            val detail = (status as? ConnectionStatus.WaitingToReconnect)?.lastError
            Text(
                statusText(status) + (detail?.let { " · $it" } ?: ""),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSecondaryContainer,
                maxLines = 2,
                modifier = Modifier.weight(1f),
            )
            if (status is ConnectionStatus.WaitingToReconnect) {
                TextButton(onClick = onRetryNow) { Text(stringResource(R.string.action_retry)) }
            }
        }
    }
}

/** Actions offered by [StopReasonDialog]. */
data class StopActions(
    val onPairAgain: () -> Unit,
    val onRetry: () -> Unit,
    val onLeave: () -> Unit,
)

/**
 * Dialog explaining why the client stopped (4401 re-pair, 4403/revoked, 4426 update, certificate change, …).
 * The client never loops on these; the user decides what happens next.
 */
@Composable
fun StopReasonDialog(reason: StopReason, serverName: String, actions: StopActions) {
    val context = LocalContext.current
    val canRepair = reason == StopReason.NeedsPairing || reason == StopReason.InvalidCredentials ||
        reason is StopReason.CertificateMismatch
    val canRetry = reason is StopReason.CertificateMismatch || reason is StopReason.Unreachable
    AlertDialog(
        onDismissRequest = actions.onLeave,
        title = { Text(Messages.stopTitle(context, reason)) },
        text = { Text(Messages.stopBody(context, reason, serverName)) },
        confirmButton = {
            when {
                canRepair -> TextButton(onClick = actions.onPairAgain) { Text(stringResource(R.string.stop_pair_again)) }
                canRetry -> TextButton(onClick = actions.onRetry) { Text(stringResource(R.string.action_retry)) }
                else -> TextButton(onClick = actions.onLeave) { Text(stringResource(R.string.action_ok)) }
            }
        },
        dismissButton = {
            Row {
                if (canRepair && canRetry) {
                    TextButton(onClick = actions.onRetry) { Text(stringResource(R.string.action_retry)) }
                }
                if (canRepair || canRetry) {
                    TextButton(onClick = actions.onLeave) { Text(stringResource(R.string.deck_back)) }
                }
            }
        },
    )
}
