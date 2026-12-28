package app.sounder.deck.ui

import app.sounder.deck.client.StopReason
import app.sounder.deck.pairing.ManualEntry
import app.sounder.deck.pairing.PairingUriError
import app.sounder.deck.protocol.ErrorCode
import app.sounder.deck.protocol.PairingPayload

/** Top-level destinations (single activity, no navigation library needed). */
enum class Screen { Servers, Scanner, Deck }

/** Contents of the manual pairing form. */
data class ManualForm(
    val hosts: String = "",
    val port: String = "",
    val code: String = "",
    /** Name/id/fingerprint prefix from mDNS, shown and cross-checked during TOFU. */
    val serverName: String = "",
    val serverId: String = "",
    val fingerprintPrefix: String? = null,
    val problems: Set<ManualEntry.Problem> = emptySet(),
)

/** The pairing dialog flow on the servers screen. */
sealed interface PairingUi {
    /** No pairing dialog. */
    data object Hidden : PairingUi

    /** Manual entry form. */
    data class Manual(val form: ManualForm) : PairingUi

    /** Fetching the certificate fingerprint of the host(s) in [form]. */
    data class Probing(val form: ManualForm) : PairingUi

    /**
     * Trust on first use: show [fingerprint] (grouped) and ask the user to compare it with `fingerprint_short`
     * on the desktop. [prefixMismatch] is true if mDNS advertised a different fingerprint prefix.
     */
    data class ConfirmFingerprint(
        val form: ManualForm,
        val entry: ManualEntry.Valid,
        val host: String,
        val fingerprint: String,
        val prefixMismatch: Boolean,
    ) : PairingUi

    /** The fingerprint probe could not reach any host. */
    data class ProbeFailed(val form: ManualForm, val message: String) : PairingUi

    /** A `sounder://pair` link from another app: confirm before pairing. */
    data class ConfirmLink(val payload: PairingPayload) : PairingUi

    /** `pair` sent; waiting for `paired`. */
    data class InProgress(val serverName: String, val retrying: Boolean = false) : PairingUi

    /** Pairing failed; [retryForm] reopens the manual form (null for QR pairing: rescan instead). */
    data class Failed(val reason: StopReason, val retryForm: ManualForm?) : PairingUi
}

/** Snackbar-worthy one-shot messages. */
sealed interface UiMessage {
    /** The spam guard refused a play (also triggers a "reject" haptic). */
    data class RateLimited(val clipName: String, val retryAfterMs: Long) : UiMessage

    /** Non-fatal server error. */
    data class ServerError(val code: ErrorCode, val message: String) : UiMessage

    /** A command could not be sent (not connected). */
    data object NotConnected : UiMessage

    /** Preview audio was not a playable WAV. */
    data object PreviewFailed : UiMessage

    /** A scanned/opened link was not a valid pairing URI. */
    data class InvalidPairingLink(val error: PairingUriError) : UiMessage

    /** Pairing succeeded. */
    data class Paired(val serverName: String) : UiMessage

    /** Favorites order sent. */
    data object FavoritesReordered : UiMessage
}
