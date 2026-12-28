package app.sounder.deck.transport

import app.sounder.deck.TestData.OTHER_FP
import app.sounder.deck.security.Fingerprint
import java.net.InetAddress
import java.net.ServerSocket
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.runBlocking
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okhttp3.tls.HandshakeCertificates
import okhttp3.tls.HeldCertificate
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/**
 * Real TLS WebSocket round trips against a loopback [MockWebServer] whose self-signed certificate has no
 * subject alternative names (so these also prove hostname verification is skipped).
 */
class OkHttpDeckTransportTest {

    private val cert = HeldCertificate.Builder().commonName("Sounder Desktop").build()
    private val fp = Fingerprint.sha256Hex(cert.certificate.encoded)
    private val loopback = InetAddress.getByName("127.0.0.1")
    private lateinit var server: MockWebServer
    private val transport = OkHttpDeckTransport(connectTimeoutMs = 2_000)

    /** Everything the client-side listener saw, in order. */
    private val events = LinkedBlockingQueue<String>()

    /** Frames the server received. */
    private val serverInbox = LinkedBlockingQueue<String>()

    private val listener = object : TransportListener {
        override fun onOpen() {
            events += "open"
        }

        override fun onText(text: String) {
            events += "text:$text"
        }

        override fun onClosed(code: Int, reason: String) {
            events += "closed:$code:$reason"
        }

        override fun onFailure(failure: TransportFailure) {
            events += "failure:" + when (failure) {
                is TransportFailure.PinMismatch -> "pin:${failure.expected}:${failure.actual}"
                is TransportFailure.Network -> "network"
                TransportFailure.InvalidPin -> "invalidPin"
            }
        }
    }

    private fun next(): String = events.poll(10, TimeUnit.SECONDS) ?: error("timed out waiting for a transport event")

    @Before
    fun setUp() {
        server = MockWebServer()
        server.useHttps(HandshakeCertificates.Builder().heldCertificate(cert).build().sslSocketFactory())
        server.start(loopback, 0)
    }

    @After
    fun tearDown() {
        server.close()
    }

    private fun endpoint() = Endpoint("127.0.0.1", server.port)

    /** The server greets, echoes `ping`s and closes with the code requested by a `close:<code>` frame. */
    private fun scriptedServer() = object : WebSocketListener() {
        override fun onOpen(webSocket: WebSocket, response: Response) {
            webSocket.send("""{"ev":"welcome"}""")
        }

        override fun onMessage(webSocket: WebSocket, text: String) {
            serverInbox += text
            when {
                text.startsWith("close:") -> webSocket.close(text.removePrefix("close:").toInt(), "bye")
                else -> webSocket.send("echo:$text")
            }
        }

        override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
            serverInbox += "closing:$code:$reason"
            webSocket.close(1000, null)
        }
    }

    @Test
    fun `pinned connection exchanges frames and reports the server close code`() {
        server.enqueue(MockResponse.Builder().webSocketUpgrade(scriptedServer()).build())
        val conn = transport.open(endpoint(), fp, listener)
        assertEquals("open", next())
        assertEquals("""text:{"ev":"welcome"}""", next())

        assertTrue(conn.send("hello"))
        assertEquals("text:echo:hello", next())
        assertEquals("hello", serverInbox.poll(5, TimeUnit.SECONDS))

        assertTrue(conn.send("close:4403"))
        assertEquals("closed:4403:bye", next())
        assertFalse("no sends after the terminal callback", conn.send("late"))
        assertNull(events.poll(300, TimeUnit.MILLISECONDS))

        val request = server.takeRequest(5, TimeUnit.SECONDS)!!
        assertEquals("/ws", request.url.encodedPath)
    }

    @Test
    fun `going away close is delivered`() {
        server.enqueue(MockResponse.Builder().webSocketUpgrade(scriptedServer()).build())
        val conn = transport.open(endpoint(), fp.uppercase(), listener)
        assertEquals("open", next())
        next() // welcome
        conn.send("close:1001")
        assertEquals("closed:1001:bye", next())
    }

    @Test
    fun `a different certificate is reported as a pin mismatch`() {
        server.enqueue(MockResponse.Builder().webSocketUpgrade(scriptedServer()).build())
        transport.open(endpoint(), OTHER_FP, listener)
        assertEquals("failure:pin:$OTHER_FP:$fp", next())
        assertNull(events.poll(300, TimeUnit.MILLISECONDS))
    }

    @Test
    fun `an invalid pin fails immediately`() {
        val conn = transport.open(endpoint(), "not-a-fingerprint", listener)
        assertEquals("failure:invalidPin", events.poll())
        assertFalse(conn.send("x"))
        conn.close(1000, null)
        conn.cancel()
    }

    @Test
    fun `refused connections are network failures`() {
        val port = ServerSocket(0, 1, loopback).use { it.localPort }
        transport.open(Endpoint("127.0.0.1", port), fp, listener)
        assertEquals("failure:network", next())
    }

    @Test
    fun `a non websocket response is a network failure`() {
        server.enqueue(MockResponse.Builder().code(404).body("nope").build())
        transport.open(endpoint(), fp, listener)
        assertEquals("failure:network", next())
    }

    @Test
    fun `closing locally suppresses further callbacks`() {
        server.enqueue(MockResponse.Builder().webSocketUpgrade(scriptedServer()).build())
        val conn = transport.open(endpoint(), fp, listener)
        assertEquals("open", next())
        next() // welcome
        conn.close(1000, "client disconnect")
        assertFalse(conn.send("after close"))
        assertEquals("closing:1000:client disconnect", serverInbox.poll(5, TimeUnit.SECONDS))
        assertNull(events.poll(500, TimeUnit.MILLISECONDS))
    }

    @Test
    fun `certificate probe captures the fingerprint without completing the handshake`() = runBlocking {
        val probe = TlsCertificateProbe(timeoutMs = 2_000)
        val dead = Endpoint("127.0.0.1", ServerSocket(0, 1, loopback).use { it.localPort })
        val result = probe.probe(listOf(dead, endpoint()))
        assertEquals(ProbeResult.Fingerprint(endpoint(), fp), result)
    }

    @Test
    fun `certificate probe reports unreachable hosts`() = runBlocking {
        val probe = TlsCertificateProbe(timeoutMs = 1_000)
        val port = ServerSocket(0, 1, loopback).use { it.localPort }
        val result = probe.probe(listOf(Endpoint("127.0.0.1", port)))
        assertTrue(result is ProbeResult.Unreachable)
        assertTrue((result as ProbeResult.Unreachable).message.startsWith("127.0.0.1:$port"))
        assertTrue(probe.probe(emptyList()) is ProbeResult.Unreachable)
    }

    @Test
    fun `endpoint formatting brackets IPv6 literals`() {
        assertEquals("wss://10.0.0.1:47820/ws", Endpoint("10.0.0.1", 47820).webSocketUrl)
        assertEquals("wss://[fe80::1]:47820/ws", Endpoint("fe80::1", 47820).webSocketUrl)
        assertEquals("[::1]:1", Endpoint("[::1]", 1).authority)
        assertEquals("my-pc.local:5", Endpoint("my-pc.local", 5).toString())
    }
}
