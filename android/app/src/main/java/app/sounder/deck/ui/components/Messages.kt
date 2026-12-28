package app.sounder.deck.ui.components

import android.content.Context
import app.sounder.deck.R
import app.sounder.deck.client.StopReason
import app.sounder.deck.pairing.PairingUriError
import app.sounder.deck.protocol.ErrorCode
import app.sounder.deck.security.Fingerprint
import app.sounder.deck.ui.UiMessage
import java.util.Locale

/** User-facing text for one-shot messages and stop reasons. */
object Messages {
    /** Snackbar text for [m]. */
    fun text(context: Context, m: UiMessage): String = when (m) {
        is UiMessage.RateLimited -> context.getString(
            R.string.msg_rate_limited,
            m.clipName,
            String.format(Locale.getDefault(), "%.1f", m.retryAfterMs.coerceAtLeast(0) / 1000f),
        )
        is UiMessage.ServerError -> context.getString(R.string.msg_server_error, m.message.ifBlank { m.code.name })
        UiMessage.NotConnected -> context.getString(R.string.msg_not_connected)
        UiMessage.PreviewFailed -> context.getString(R.string.msg_preview_failed)
        is UiMessage.InvalidPairingLink -> context.getString(
            if (m.error == PairingUriError.UnsupportedVersion) R.string.msg_invalid_link_version else R.string.msg_invalid_link,
        )
        is UiMessage.Paired -> context.getString(R.string.msg_paired, m.serverName)
        UiMessage.FavoritesReordered -> context.getString(R.string.deck_reorder_sent)
    }

    /** Dialog title for a stop reason. */
    fun stopTitle(context: Context, reason: StopReason): String = context.getString(
        when (reason) {
            StopReason.NeedsPairing -> R.string.stop_needs_pairing_title
            is StopReason.PairingRejected -> R.string.pair_failed_title
            StopReason.Revoked -> R.string.stop_revoked_title
            StopReason.UpdateRequired -> R.string.stop_update_title
            is StopReason.CertificateMismatch -> R.string.stop_cert_title
            is StopReason.Unreachable -> R.string.stop_unreachable_title
            StopReason.InvalidCredentials -> R.string.stop_invalid_title
        },
    )

    /** Dialog body for a stop reason; [serverName] names the desktop where relevant. */
    fun stopBody(context: Context, reason: StopReason, serverName: String): String = when (reason) {
        StopReason.NeedsPairing -> context.getString(R.string.stop_needs_pairing_body, serverName)
        is StopReason.PairingRejected -> context.getString(
            if (reason.code == ErrorCode.PairingExpired) R.string.pair_failed_expired else R.string.pair_failed_code,
        )
        StopReason.Revoked -> context.getString(R.string.stop_revoked_body)
        StopReason.UpdateRequired -> context.getString(R.string.stop_update_body)
        is StopReason.CertificateMismatch -> context.getString(
            R.string.stop_cert_body,
            Fingerprint.short(reason.expected),
            Fingerprint.short(reason.actual),
        )
        is StopReason.Unreachable -> context.getString(R.string.pair_probe_failed_body, reason.message)
        StopReason.InvalidCredentials -> context.getString(R.string.stop_invalid_body)
    }
}
