package app.sounder.deck.client

import app.sounder.deck.protocol.ErrorCode
import app.sounder.deck.protocol.PlaybackState
import app.sounder.deck.transport.Endpoint

/**
 * Everything needed to reconnect to a paired desktop (persisted by the settings repository).
 *
 * @property hosts addresses to try in order (the last one that worked first).
 * @property fingerprint pinned `SHA-256(leaf cert DER)`, lowercase hex.
 * @property token device token; empty if it could not be decrypted (the user must pair again).
 */
data class ServerCredentials(
    val serverId: String,
    val serverName: String,
    val hosts: List<String>,
    val port: Int,
    val fingerprint: String,
    val deviceId: String,
    val token: String,
    val pairedAtMs: Long = 0,
) {
    /** True if the token is usable for `hello`. */
    val hasToken: Boolean get() = token.isNotEmpty() && deviceId.isNotEmpty()

    /** Endpoints in failover order. */
    val endpoints: List<Endpoint> get() = hosts.map { Endpoint(it, port) }

    /** Debug-safe rendering (never prints the token). */
    override fun toString(): String =
        "ServerCredentials(serverId=$serverId, serverName=$serverName, hosts=$hosts, port=$port, deviceId=$deviceId)"
}

/** A pairing attempt with a one-time code, against a fingerprint from the QR or confirmed by the user. */
data class PairingRequest(
    val hosts: List<String>,
    val port: Int,
    val code: String,
    val fingerprint: String,
    /** Server id/name from the QR (or discovery), used until `paired` reports the real ones. */
    val serverIdHint: String = "",
    val serverNameHint: String = "",
) {
    /** Endpoints in failover order. */
    val endpoints: List<Endpoint> get() = hosts.map { Endpoint(it, port) }

    /** Debug-safe rendering (never prints the code). */
    override fun toString(): String = "PairingRequest(hosts=$hosts, port=$port, serverIdHint=$serverIdHint)"
}

/** How this phone introduces itself. */
data class ClientIdentity(
    val deviceName: String,
    /** e.g. `android 15`. */
    val platform: String,
    val appVersion: String,
)

/** Why the client stopped trying to connect. */
sealed interface StopReason {
    /** Server closed with 4401 for saved credentials: offer "Pair again" (credentials are kept). */
    data object NeedsPairing : StopReason

    /** The pairing code was refused (`invalidPairingCode` / `pairingExpired`, close 4401). */
    data class PairingRejected(val code: ErrorCode?) : StopReason

    /** Device revoked on the desktop (`revoked` event or close 4403); credentials were forgotten. */
    data object Revoked : StopReason

    /** Protocol mismatch (close 4426): the app must be updated. */
    data object UpdateRequired : StopReason

    /** A host answered with a different certificate than the pinned one. */
    data class CertificateMismatch(val expected: String, val actual: String) : StopReason

    /** A pairing attempt could not reach any host. */
    data class Unreachable(val message: String) : StopReason

    /** Saved credentials are unusable (no token / bad fingerprint). */
    data object InvalidCredentials : StopReason
}

/** Connection lifecycle as shown in the UI. */
sealed interface ConnectionStatus {
    /** Not connected and not trying. */
    data object Idle : ConnectionStatus

    /** Opening a TLS WebSocket to [host] ([attempt] = consecutive failed rounds so far). */
    data class Connecting(val host: String, val attempt: Int) : ConnectionStatus

    /** Socket open; `hello`/`pair` sent, waiting for `welcome`. */
    data class Authenticating(val host: String, val pairing: Boolean) : ConnectionStatus

    /** Authenticated. [rttMs] is the last ping round trip. */
    data class Connected(val host: String, val serverName: String, val rttMs: Long?) : ConnectionStatus

    /** Waiting [delayMs] before reconnect attempt number [attempt]. */
    data class WaitingToReconnect(val attempt: Int, val delayMs: Long, val lastError: String?) : ConnectionStatus

    /** Gave up; see [reason]. */
    data class Stopped(val reason: StopReason) : ConnectionStatus
}

/** Live playback of one clip, for progress rings. */
data class ClipPlayback(
    val clipId: String,
    val state: PlaybackState,
    val posMs: Long,
    val durMs: Long,
    /** Client clock (ms) when this update arrived; progress can be extrapolated from it. */
    val receivedAtMs: Long,
) {
    /** Progress in 0..1 at client time [nowMs]. */
    fun progressAt(nowMs: Long): Float {
        if (durMs <= 0) return 0f
        val pos = if (state == PlaybackState.Playing) posMs + (nowMs - receivedAtMs).coerceAtLeast(0) else posMs
        return (pos.toFloat() / durMs).coerceIn(0f, 1f)
    }
}

/** One-shot notifications for the UI. */
sealed interface DeckEvent {
    /** Pairing succeeded; [credentials] were handed to the [CredentialSink]. */
    data class Paired(val credentials: ServerCredentials) : DeckEvent

    /** The spam guard refused a `play`. */
    data class RateLimited(val clipId: String, val retryAfterMs: Long) : DeckEvent

    /** A desktop macro asked to show a page. */
    data class ShowPage(val pageId: String) : DeckEvent

    /** Preview audio for [clipId] (mono 16-bit WAV, base64). */
    data class Preview(val requestId: String, val clipId: String, val mime: String, val dataB64: String) : DeckEvent

    /** Server-side query answer. */
    data class QueryResult(val requestId: String, val clipIds: List<String>, val total: Long) : DeckEvent

    /** A non-fatal server error (e.g. `unknownClip`, `badRequest`). */
    data class ServerError(val code: ErrorCode, val message: String, val requestId: String?) : DeckEvent
}

/** Persists credential changes decided by the client state machine. */
interface CredentialSink {
    /** Store (insert or replace by server id) [credentials]. */
    suspend fun save(credentials: ServerCredentials)

    /** Delete the credentials of [serverId] (revoked). */
    suspend fun forget(serverId: String)
}

/**
 * Timing policy. Backoff doubles from [initialBackoffMs] to [maxBackoffMs] (0.5 s -> 8 s by default) and
 * resets after a successful `welcome`.
 */
data class ReconnectPolicy(
    val initialBackoffMs: Long = 500,
    val maxBackoffMs: Long = 8_000,
    /** Client `ping` cadence. */
    val pingIntervalMs: Long = 5_000,
    /** Consider the connection dead after this long without any inbound frame. */
    val silenceTimeoutMs: Long = 15_000,
    /** Give up if `welcome` does not arrive this long after the socket opened. */
    val authTimeoutMs: Long = 10_000,
    /** Pairing attempts stop after this many failed rounds over all hosts (resumes retry forever). */
    val maxPairingRounds: Int = 3,
) {
    /** Delay before reconnect attempt [attempt] (1-based). */
    fun backoffFor(attempt: Int): Long {
        if (attempt <= 1) return initialBackoffMs
        var d = initialBackoffMs
        repeat(attempt - 1) {
            d *= 2
            if (d >= maxBackoffMs) return maxBackoffMs
        }
        return d.coerceAtMost(maxBackoffMs)
    }
}
