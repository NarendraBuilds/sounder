package app.sounder.deck.transport

import app.sounder.deck.security.FingerprintPinning
import app.sounder.deck.security.PinnedTrustManager
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString

/**
 * [DeckTransport] over OkHttp WebSockets with certificate pinning: the TLS layer trusts only the
 * certificate whose `SHA-256(DER)` equals the pin, and hostname verification is skipped (LAN IPs change).
 *
 * Heartbeats are application-level (`ping` ops sent by the client state machine), so OkHttp's protocol
 * pings are disabled.
 */
class OkHttpDeckTransport(
    base: OkHttpClient = OkHttpClient(),
    private val connectTimeoutMs: Long = DEFAULT_CONNECT_TIMEOUT_MS,
) : DeckTransport {
    private val base: OkHttpClient = base.newBuilder()
        .connectTimeout(connectTimeoutMs, TimeUnit.MILLISECONDS)
        .readTimeout(HANDSHAKE_READ_TIMEOUT_MS, TimeUnit.MILLISECONDS)
        .writeTimeout(HANDSHAKE_READ_TIMEOUT_MS, TimeUnit.MILLISECONDS)
        .pingInterval(0, TimeUnit.MILLISECONDS)
        .retryOnConnectionFailure(false)
        .build()

    private val lock = Any()
    private var cachedPin: String? = null
    private var cachedClient: OkHttpClient? = null

    /** A client pinned to [pin]; reuses the last one so connection pools and threads are shared. */
    private fun clientFor(pin: String): OkHttpClient? {
        synchronized(lock) {
            if (cachedPin == pin) cachedClient?.let { return it }
            val tm = PinnedTrustManager.forFingerprint(pin) ?: return null
            val client = base.newBuilder()
                .sslSocketFactory(FingerprintPinning.socketFactory(tm), tm)
                .hostnameVerifier(FingerprintPinning.pinnedHostnameVerifier)
                .build()
            cachedPin = tm.pin
            cachedClient = client
            return client
        }
    }

    override fun open(endpoint: Endpoint, pinnedFingerprint: String, listener: TransportListener): TransportConnection {
        val client = clientFor(pinnedFingerprint)
        if (client == null) {
            listener.onFailure(TransportFailure.InvalidPin)
            return DeadConnection
        }
        val request = try {
            Request.Builder().url(endpoint.webSocketUrl).build()
        } catch (e: IllegalArgumentException) {
            listener.onFailure(TransportFailure.Network("invalid address ${endpoint.authority}: ${e.message}"))
            return DeadConnection
        }
        val conn = OkHttpConnection(listener)
        conn.attach(client.newWebSocket(request, conn.callbacks))
        return conn
    }

    private class OkHttpConnection(private val listener: TransportListener) : TransportConnection {
        /** Set once a terminal callback was delivered or the owner closed/cancelled us. */
        private val done = AtomicBoolean(false)

        @Volatile
        private var socket: WebSocket? = null

        fun attach(ws: WebSocket) {
            socket = ws
            if (done.get()) ws.cancel()
        }

        val callbacks = object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                if (!done.get()) listener.onOpen()
            }

            override fun onMessage(webSocket: WebSocket, text: String) {
                if (!done.get()) listener.onText(text)
            }

            override fun onMessage(webSocket: WebSocket, bytes: ByteString) {
                // Binary frames are not part of the protocol; ignore them.
            }

            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                // Complete the closing handshake; 1000 is always a legal code to answer with.
                webSocket.close(CLOSE_NORMAL, null)
                if (done.compareAndSet(false, true)) listener.onClosed(code, reason)
            }

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                if (done.compareAndSet(false, true)) listener.onClosed(code, reason)
            }

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                if (!done.compareAndSet(false, true)) return
                val mismatch = FingerprintPinning.findPinMismatch(t)
                val failure = if (mismatch != null) {
                    TransportFailure.PinMismatch(mismatch.expected, mismatch.actual)
                } else {
                    val http = response?.let { " (HTTP ${it.code})" }.orEmpty()
                    TransportFailure.Network((t.message ?: t.javaClass.simpleName) + http)
                }
                listener.onFailure(failure)
            }
        }

        override fun send(text: String): Boolean = !done.get() && socket?.send(text) == true

        override fun close(code: Int, reason: String?) {
            if (done.compareAndSet(false, true)) {
                val ws = socket ?: return
                val closed = try {
                    ws.close(code, reason?.take(MAX_REASON_CHARS))
                } catch (_: IllegalArgumentException) {
                    // Reserved close code: fall back to a normal close.
                    ws.close(CLOSE_NORMAL, null)
                }
                if (!closed) ws.cancel()
            }
        }

        override fun cancel() {
            done.set(true)
            socket?.cancel()
        }
    }

    private object DeadConnection : TransportConnection {
        override fun send(text: String): Boolean = false
        override fun close(code: Int, reason: String?) = Unit
        override fun cancel() = Unit
    }

    companion object {
        /** TCP connect timeout per host; LAN hosts answer fast, so failover stays quick. */
        const val DEFAULT_CONNECT_TIMEOUT_MS: Long = 3_000

        /** Read/write timeout for the TLS + upgrade handshake. */
        const val HANDSHAKE_READ_TIMEOUT_MS: Long = 10_000

        private const val CLOSE_NORMAL = 1000

        /** Close reasons are limited to 123 UTF-8 bytes; our reasons are ASCII. */
        private const val MAX_REASON_CHARS = 120
    }
}
