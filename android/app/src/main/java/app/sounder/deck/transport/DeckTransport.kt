package app.sounder.deck.transport

/** One `host:port` the deck server may be reachable at. */
data class Endpoint(val host: String, val port: Int) {
    /** Host formatted for a URL authority (IPv6 literals bracketed). */
    val authority: String get() = if (':' in host && !host.startsWith("[")) "[$host]:$port" else "$host:$port"

    /** WebSocket URL of the deck endpoint. */
    val webSocketUrl: String get() = "wss://$authority/ws"

    override fun toString(): String = authority
}

/** Why a transport connection failed (as opposed to a clean close with a close code). */
sealed interface TransportFailure {
    /** The server's certificate does not match the pinned fingerprint. Never retried automatically. */
    data class PinMismatch(val expected: String, val actual: String) : TransportFailure

    /** Host unreachable, connection refused/reset, timeout, TLS failure, bad HTTP upgrade… */
    data class Network(val message: String) : TransportFailure

    /** The pinned fingerprint is not a valid SHA-256 hex string (corrupted credentials). */
    data object InvalidPin : TransportFailure
}

/** Callbacks for one connection. May be invoked from any thread; at most one terminal callback is delivered. */
interface TransportListener {
    /** The WebSocket handshake (and TLS pin check) succeeded. */
    fun onOpen()

    /** One UTF-8 text frame arrived. Binary frames are dropped by the transport. */
    fun onText(text: String)

    /** Terminal: the server closed the WebSocket with [code]. */
    fun onClosed(code: Int, reason: String)

    /** Terminal: the connection failed or dropped without a close frame. */
    fun onFailure(failure: TransportFailure)
}

/** A live (or opening) connection. */
interface TransportConnection {
    /** Queue one text frame. Returns false if the connection is closing/closed or the queue is full. */
    fun send(text: String): Boolean

    /** Start a graceful close. No further callbacks are delivered for this connection. */
    fun close(code: Int, reason: String?)

    /** Drop the connection immediately. No further callbacks are delivered for this connection. */
    fun cancel()
}

/** Opens pinned WebSocket connections to a deck server. Implemented with OkHttp; faked in tests. */
interface DeckTransport {
    /**
     * Connect to `wss://<endpoint>/ws`, trusting only the certificate whose SHA-256 is [pinnedFingerprint].
     * Never throws: problems are reported via [TransportListener.onFailure].
     */
    fun open(endpoint: Endpoint, pinnedFingerprint: String, listener: TransportListener): TransportConnection
}
