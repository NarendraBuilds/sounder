package app.sounder.deck.client

import app.sounder.deck.protocol.ClientMsg
import app.sounder.deck.protocol.Decoded
import app.sounder.deck.protocol.ProtocolCodec
import app.sounder.deck.protocol.ServerMsg
import app.sounder.deck.transport.DeckTransport
import app.sounder.deck.transport.Endpoint
import app.sounder.deck.transport.TransportConnection
import app.sounder.deck.transport.TransportFailure
import app.sounder.deck.transport.TransportListener

/** In-memory [DeckTransport]: every [open] creates a [FakeConnection] the test drives by hand. */
class FakeTransport : DeckTransport {
    val connections = mutableListOf<FakeConnection>()

    val last: FakeConnection get() = connections.last()

    override fun open(endpoint: Endpoint, pinnedFingerprint: String, listener: TransportListener): TransportConnection =
        FakeConnection(endpoint, pinnedFingerprint, listener).also { connections += it }
}

/** One fake WebSocket. Methods named after the server side (`serverSend`, `serverClose`) inject inbound events. */
class FakeConnection(
    val endpoint: Endpoint,
    val pin: String,
    private val listener: TransportListener,
) : TransportConnection {
    val sentText = mutableListOf<String>()
    var closedWith: Int? = null
    var cancelled = false

    val isOpenForSend: Boolean get() = closedWith == null && !cancelled

    /** Client messages sent so far, decoded. */
    val sent: List<ClientMsg>
        get() = sentText.map { (ProtocolCodec.decodeClient(it) as Decoded.Message).msg }

    override fun send(text: String): Boolean {
        if (!isOpenForSend) return false
        sentText += text
        return true
    }

    override fun close(code: Int, reason: String?) {
        if (closedWith == null) closedWith = code
    }

    override fun cancel() {
        cancelled = true
    }

    fun open() = listener.onOpen()

    fun serverSend(msg: ServerMsg) = listener.onText(ProtocolCodec.encodeServer(msg))

    fun serverSendRaw(text: String) = listener.onText(text)

    fun serverClose(code: Int, reason: String = "") = listener.onClosed(code, reason)

    fun fail(failure: TransportFailure = TransportFailure.Network("connection refused")) = listener.onFailure(failure)
}

/** Records what the client asked to persist. */
class RecordingSink : CredentialSink {
    val saved = mutableListOf<ServerCredentials>()
    val forgotten = mutableListOf<String>()

    override suspend fun save(credentials: ServerCredentials) {
        saved += credentials
    }

    override suspend fun forget(serverId: String) {
        forgotten += serverId
    }
}
