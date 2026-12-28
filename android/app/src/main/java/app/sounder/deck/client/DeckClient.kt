package app.sounder.deck.client

import app.sounder.deck.library.LibraryState
import app.sounder.deck.protocol.ClientMsg
import app.sounder.deck.protocol.DeckState
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * Connection to one Sounder desktop: transport, authentication, heartbeats, reconnects and library sync.
 * All methods are thread-safe and non-blocking.
 */
interface DeckClient {
    /** Connection lifecycle. */
    val status: StateFlow<ConnectionStatus>

    /** The server this client is bound to (updated after pairing). Null when idle. */
    val server: StateFlow<ServerCredentials?>

    /** Library mirror (snapshot + deltas). */
    val library: StateFlow<LibraryState>

    /** Latest desktop state, null until the first `state` event. */
    val deckState: StateFlow<DeckState?>

    /** Clips currently queued/playing, by clip id. */
    val playback: StateFlow<Map<String, ClipPlayback>>

    /** One-shot events (rate limits, previews, page switches, pairing results…). */
    val events: SharedFlow<DeckEvent>

    /** Connect with saved credentials (`hello`), reconnecting with backoff until [disconnect]. */
    fun connect(credentials: ServerCredentials)

    /** Pair with a one-time code (`pair`); on success the client continues as a normal session. */
    fun pair(request: PairingRequest)

    /** Close the connection and stop reconnecting. */
    fun disconnect()

    /**
     * Skip the current backoff delay (network came back / user tapped retry). Does nothing unless waiting to
     * reconnect; a [ConnectionStatus.Stopped] client needs [connect] or [pair].
     */
    fun reconnectNow()

    /** Send a command if connected and authenticated. Returns false if it was not sent. */
    fun send(msg: ClientMsg): Boolean
}
