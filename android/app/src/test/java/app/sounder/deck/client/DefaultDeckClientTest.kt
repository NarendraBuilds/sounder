package app.sounder.deck.client

import app.sounder.deck.TestData
import app.sounder.deck.TestData.FP
import app.sounder.deck.TestData.OTHER_FP
import app.sounder.deck.protocol.ClientMsg
import app.sounder.deck.protocol.ErrorCode
import app.sounder.deck.protocol.PlaybackState
import app.sounder.deck.protocol.ServerMsg
import app.sounder.deck.transport.Endpoint
import app.sounder.deck.transport.TransportFailure
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DefaultDeckClientTest {

    private val identity = ClientIdentity(deviceName = "Pixel 8", platform = "android 15", appVersion = "1.0.0")
    private val welcome = ServerMsg.Welcome("srv_1", "Gaming Rig", 1, "0.1.0", "d_1")

    /** Test harness: client + fakes, all on the test scheduler. */
    private class Harness(
        val scope: TestScope,
        val client: DefaultDeckClient,
        val transport: FakeTransport,
        val sink: RecordingSink,
        val events: MutableList<DeckEvent>,
    ) {
        val status: ConnectionStatus get() = client.status.value

        fun settle() = scope.runCurrent()

        fun advance(ms: Long) {
            scope.advanceTimeBy(ms)
            scope.runCurrent()
        }

        /** Open the last connection and answer `welcome`. */
        fun authenticate(msg: ServerMsg.Welcome) {
            transport.last.open()
            settle()
            transport.last.serverSend(msg)
            settle()
        }
    }

    private fun TestScope.harness(policy: ReconnectPolicy = ReconnectPolicy()): Harness {
        val transport = FakeTransport()
        val sink = RecordingSink()
        val client = DefaultDeckClient(
            transport = transport,
            scope = backgroundScope,
            identity = identity,
            sink = sink,
            clock = { testScheduler.currentTime },
            policy = policy,
        )
        val events = mutableListOf<DeckEvent>()
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { client.events.collect { events += it } }
        return Harness(this, client, transport, sink, events)
    }

    private fun Harness.connected(creds: ServerCredentials = TestData.creds()): FakeConnection {
        client.connect(creds)
        settle()
        authenticate(welcome)
        assertTrue("expected Connected, was $status", status is ConnectionStatus.Connected)
        return transport.last
    }

    // ---- hello / welcome ----

    @Test
    fun `resume sends hello and connects on welcome`() = runTest {
        val h = harness()
        h.client.connect(TestData.creds())
        h.settle()
        assertEquals(1, h.transport.connections.size)
        val conn = h.transport.last
        assertEquals(Endpoint("192.168.1.10", 47820), conn.endpoint)
        assertEquals(FP, conn.pin)
        assertEquals(ConnectionStatus.Connecting("192.168.1.10", 0), h.status)
        assertEquals(TestData.creds(), h.client.server.value)

        conn.open()
        h.settle()
        assertEquals(ConnectionStatus.Authenticating("192.168.1.10", pairing = false), h.status)
        assertEquals(listOf<ClientMsg>(ClientMsg.Hello("d_1", "tok", 1, "1.0.0")), conn.sent)
        assertFalse("commands are refused before welcome", h.client.send(ClientMsg.Play("c")))

        conn.serverSend(welcome)
        h.settle()
        assertEquals(ConnectionStatus.Connected("192.168.1.10", "Gaming Rig", null), h.status)
        assertTrue(h.client.send(ClientMsg.Play("c")))
        assertEquals(ClientMsg.Play("c"), conn.sent.last())
    }

    @Test
    fun `welcome with a new server name updates the saved credentials`() = runTest {
        val h = harness()
        h.client.connect(TestData.creds())
        h.settle()
        h.authenticate(welcome.copy(serverName = "Streaming PC"))
        assertEquals("Streaming PC", (h.status as ConnectionStatus.Connected).serverName)
        assertEquals("Streaming PC", h.client.server.value?.serverName)
        assertEquals("Streaming PC", h.sink.saved.single().serverName)
    }

    @Test
    fun `connecting twice with the same credentials keeps the connection`() = runTest {
        val h = harness()
        h.connected()
        h.client.connect(TestData.creds())
        h.settle()
        assertEquals(1, h.transport.connections.size)
        assertTrue(h.status is ConnectionStatus.Connected)
    }

    @Test
    fun `connecting to another server closes the old connection and resets the library`() = runTest {
        val h = harness()
        val first = h.connected()
        first.serverSend(TestData.snapshot(3, listOf(TestData.clip("a"))))
        h.settle()
        assertEquals(3L, h.client.library.value.version)

        h.client.connect(TestData.creds(serverId = "srv_2", hosts = listOf("10.0.0.2")))
        h.settle()
        assertEquals(1000, first.closedWith)
        assertEquals(2, h.transport.connections.size)
        assertEquals("10.0.0.2", h.transport.last.endpoint.host)
        assertNull(h.client.library.value.version)
        assertNull(h.client.deckState.value)
    }

    // ---- heartbeats ----

    @Test
    fun `pings every five seconds and measures rtt`() = runTest {
        val h = harness()
        val conn = h.connected()
        val t0 = testScheduler.currentTime
        assertEquals(ClientMsg.Ping(t0), conn.sent.last())

        h.advance(42)
        conn.serverSend(ServerMsg.Pong(ts = t0, serverTs = 999))
        h.settle()
        assertEquals(42L, (h.status as ConnectionStatus.Connected).rttMs)

        h.advance(5_000 - 42)
        assertEquals(ClientMsg.Ping(t0 + 5_000), conn.sent.last())
        assertEquals(2, conn.sent.count { it is ClientMsg.Ping })
    }

    @Test
    fun `implausible pongs do not change rtt`() = runTest {
        val h = harness()
        val conn = h.connected()
        conn.serverSend(ServerMsg.Pong(ts = testScheduler.currentTime + 10_000, serverTs = 0))
        h.settle()
        assertNull((h.status as ConnectionStatus.Connected).rttMs)
    }

    @Test
    fun `silence longer than the timeout reconnects`() = runTest {
        val h = harness()
        val conn = h.connected()
        h.advance(15_000)
        assertTrue(h.status is ConnectionStatus.Connected)
        h.advance(5_000)
        assertEquals(ConnectionStatus.WaitingToReconnect(1, 500, "server stopped responding"), h.status)
        assertTrue(conn.cancelled)
        assertFalse(h.client.send(ClientMsg.StopAll))
    }

    @Test
    fun `answered pings keep the connection alive`() = runTest {
        val h = harness()
        val conn = h.connected()
        repeat(12) {
            conn.serverSend(ServerMsg.Pong((conn.sent.last() as ClientMsg.Ping).ts, 0))
            h.advance(5_000)
        }
        assertTrue(h.status is ConnectionStatus.Connected)
        assertEquals(1, h.transport.connections.size)
    }

    @Test
    fun `missing welcome times out and reconnects`() = runTest {
        val h = harness()
        h.client.connect(TestData.creds())
        h.settle()
        h.transport.last.open()
        h.advance(9_999)
        assertTrue(h.status is ConnectionStatus.Authenticating)
        h.advance(1)
        assertEquals(ConnectionStatus.WaitingToReconnect(1, 500, "no welcome from server"), h.status)
        assertTrue(h.transport.last.cancelled)
    }

    // ---- reconnects and failover ----

    @Test
    fun `going away reconnects with exponential backoff capped at eight seconds`() = runTest {
        val h = harness()
        val conn = h.connected()
        conn.serverClose(1001, "shutting down")
        h.settle()
        assertEquals(ConnectionStatus.WaitingToReconnect(1, 500, "closed by server (1001: shutting down)"), h.status)

        val expected = listOf(500L, 1_000L, 2_000L, 4_000L, 8_000L, 8_000L)
        for ((i, delayMs) in expected.withIndex()) {
            val attempt = i + 1
            assertEquals(delayMs, (h.status as ConnectionStatus.WaitingToReconnect).delayMs)
            h.advance(delayMs - 1)
            assertEquals("no reconnect before the delay", attempt, h.transport.connections.size)
            h.advance(1)
            assertEquals(attempt + 1, h.transport.connections.size)
            assertEquals(ConnectionStatus.Connecting("192.168.1.10", attempt), h.status)
            h.transport.last.fail(TransportFailure.Network("refused"))
            h.settle()
            assertEquals(ConnectionStatus.WaitingToReconnect(attempt + 1, ReconnectPolicy().backoffFor(attempt + 1), "refused"), h.status)
        }

        // A successful welcome resets the backoff.
        h.advance(8_000)
        h.authenticate(welcome)
        assertTrue(h.status is ConnectionStatus.Connected)
        h.transport.last.serverClose(1001)
        h.settle()
        assertEquals(500L, (h.status as ConnectionStatus.WaitingToReconnect).delayMs)
    }

    @Test
    fun `reconnect resends hello and keeps the library`() = runTest {
        val h = harness()
        val conn = h.connected()
        conn.serverSend(TestData.snapshot(1, listOf(TestData.clip("a"))))
        conn.serverSend(ServerMsg.Playback("a", PlaybackState.Playing, 0, 1000))
        h.settle()
        assertEquals(1, h.client.playback.value.size)

        conn.serverClose(1008, "queue overflow")
        h.settle()
        assertTrue("playback is cleared on disconnect", h.client.playback.value.isEmpty())
        assertEquals(1L, h.client.library.value.version)

        h.advance(500)
        h.transport.last.open()
        h.settle()
        assertEquals(listOf<ClientMsg>(ClientMsg.Hello("d_1", "tok", 1, "1.0.0")), h.transport.last.sent)
        h.transport.last.serverSend(welcome)
        h.settle()
        assertTrue(h.status is ConnectionStatus.Connected)
        assertEquals(1L, h.client.library.value.version)
    }

    @Test
    fun `fails over to the next host and moves the working host first`() = runTest {
        val h = harness()
        h.client.connect(TestData.creds(hosts = listOf("10.0.0.1", "10.0.0.2", "10.0.0.3")))
        h.settle()
        assertEquals("10.0.0.1", h.transport.last.endpoint.host)
        h.transport.last.fail()
        h.settle()
        assertEquals(ConnectionStatus.Connecting("10.0.0.2", 0), h.status)
        assertEquals("10.0.0.2", h.transport.last.endpoint.host)

        h.authenticate(welcome)
        assertEquals(ConnectionStatus.Connected("10.0.0.2", "Gaming Rig", null), h.status)
        val preferred = listOf("10.0.0.2", "10.0.0.1", "10.0.0.3")
        assertEquals(preferred, h.client.server.value?.hosts)
        assertEquals(preferred, h.sink.saved.last().hosts)

        h.transport.last.serverClose(1001)
        h.advance(500)
        assertEquals("next round starts with the last good host", "10.0.0.2", h.transport.last.endpoint.host)
    }

    @Test
    fun `a round where every host fails backs off`() = runTest {
        val h = harness()
        h.client.connect(TestData.creds(hosts = listOf("10.0.0.1", "10.0.0.2")))
        h.settle()
        h.transport.last.fail(TransportFailure.Network("timeout a"))
        h.settle()
        h.transport.last.fail(TransportFailure.Network("timeout b"))
        h.settle()
        assertEquals(ConnectionStatus.WaitingToReconnect(1, 500, "timeout b"), h.status)
        h.advance(500)
        assertEquals("10.0.0.1", h.transport.last.endpoint.host)
        assertEquals(3, h.transport.connections.size)
    }

    @Test
    fun `reconnectNow skips the backoff but never restarts a stopped client`() = runTest {
        val h = harness()
        val conn = h.connected()
        h.client.reconnectNow()
        h.settle()
        assertEquals("no effect while connected", 1, h.transport.connections.size)

        conn.serverClose(1001)
        h.settle()
        assertTrue(h.status is ConnectionStatus.WaitingToReconnect)
        h.client.reconnectNow()
        h.settle()
        assertEquals(2, h.transport.connections.size)

        h.transport.last.open()
        h.settle()
        h.transport.last.serverClose(4426)
        h.settle()
        assertEquals(ConnectionStatus.Stopped(StopReason.UpdateRequired), h.status)
        h.client.reconnectNow()
        h.advance(60_000)
        assertEquals(2, h.transport.connections.size)
    }

    @Test
    fun `callbacks from replaced connections are ignored`() = runTest {
        val h = harness()
        val old = h.connected()
        old.serverClose(1001)
        h.advance(500)
        h.authenticate(welcome)
        old.serverSend(ServerMsg.State.of(TestData.state))
        old.serverClose(4403)
        h.settle()
        assertTrue(h.status is ConnectionStatus.Connected)
        assertNull(h.client.deckState.value)
        assertTrue(h.sink.forgotten.isEmpty())
    }

    // ---- close codes ----

    @Test
    fun `4401 for saved credentials asks to pair again without looping`() = runTest {
        val h = harness()
        h.client.connect(TestData.creds())
        h.settle()
        h.transport.last.open()
        h.settle()
        h.transport.last.serverSend(ServerMsg.Error(ErrorCode.Unauthorized, "bad token", null))
        h.transport.last.serverClose(4401, "unauthorized")
        h.settle()
        assertEquals(ConnectionStatus.Stopped(StopReason.NeedsPairing), h.status)
        h.advance(120_000)
        assertEquals(1, h.transport.connections.size)
        assertTrue("credentials are kept", h.sink.forgotten.isEmpty())
        assertEquals(TestData.creds(), h.client.server.value)
        assertTrue("auth errors are not surfaced as events", h.events.isEmpty())
    }

    @Test
    fun `4403 forgets the credentials`() = runTest {
        val h = harness()
        val conn = h.connected()
        conn.serverClose(4403, "revoked")
        h.settle()
        assertEquals(ConnectionStatus.Stopped(StopReason.Revoked), h.status)
        assertEquals(listOf("srv_1"), h.sink.forgotten)
        assertNull(h.client.server.value)
        h.advance(60_000)
        assertEquals(1, h.transport.connections.size)
    }

    @Test
    fun `revoked event forgets the credentials once`() = runTest {
        val h = harness()
        val conn = h.connected()
        conn.serverSend(ServerMsg.Revoked)
        conn.serverClose(4403)
        h.settle()
        assertEquals(ConnectionStatus.Stopped(StopReason.Revoked), h.status)
        assertEquals(listOf("srv_1"), h.sink.forgotten)
        assertEquals(1000, conn.closedWith)
    }

    @Test
    fun `4426 asks for an app update`() = runTest {
        val h = harness()
        h.client.connect(TestData.creds())
        h.settle()
        h.transport.last.open()
        h.settle()
        h.transport.last.serverSend(ServerMsg.Error(ErrorCode.ProtocolMismatch, "proto 2 required", null))
        h.transport.last.serverClose(4426)
        h.settle()
        assertEquals(ConnectionStatus.Stopped(StopReason.UpdateRequired), h.status)
        h.advance(60_000)
        assertEquals(1, h.transport.connections.size)
    }

    // ---- pinning and credential validation ----

    @Test
    fun `pin mismatch stops without retrying`() = runTest {
        val h = harness()
        h.client.connect(TestData.creds())
        h.settle()
        h.transport.last.fail(TransportFailure.PinMismatch(FP, OTHER_FP))
        h.settle()
        assertEquals(ConnectionStatus.Stopped(StopReason.CertificateMismatch(FP, OTHER_FP)), h.status)
        h.advance(60_000)
        assertEquals(1, h.transport.connections.size)
    }

    @Test
    fun `pin mismatch on one host still tries the others`() = runTest {
        val h = harness()
        h.client.connect(TestData.creds(hosts = listOf("10.0.0.1", "10.0.0.2")))
        h.settle()
        h.transport.last.fail(TransportFailure.PinMismatch(FP, OTHER_FP))
        h.settle()
        assertEquals("10.0.0.2", h.transport.last.endpoint.host)
        h.authenticate(welcome)
        assertEquals("10.0.0.2", (h.status as ConnectionStatus.Connected).host)
    }

    @Test
    fun `pin mismatch wins over unreachable hosts in the same round`() = runTest {
        val h = harness()
        h.client.connect(TestData.creds(hosts = listOf("10.0.0.1", "10.0.0.2")))
        h.settle()
        h.transport.last.fail(TransportFailure.PinMismatch(FP, OTHER_FP))
        h.settle()
        h.transport.last.fail(TransportFailure.Network("refused"))
        h.settle()
        assertEquals(ConnectionStatus.Stopped(StopReason.CertificateMismatch(FP, OTHER_FP)), h.status)
    }

    @Test
    fun `unusable credentials stop before connecting`() = runTest {
        val h = harness()
        for (bad in listOf(
            TestData.creds(token = ""),
            TestData.creds(deviceId = ""),
            TestData.creds(fingerprint = "zz"),
            TestData.creds(hosts = emptyList()),
            TestData.creds(port = 0),
        )) {
            h.client.connect(bad)
            h.settle()
            assertEquals(ConnectionStatus.Stopped(StopReason.InvalidCredentials), h.status)
        }
        assertTrue(h.transport.connections.isEmpty())
    }

    @Test
    fun `invalid pin reported by the transport stops`() = runTest {
        val h = harness()
        h.client.connect(TestData.creds())
        h.settle()
        h.transport.last.fail(TransportFailure.InvalidPin)
        h.settle()
        assertEquals(ConnectionStatus.Stopped(StopReason.InvalidCredentials), h.status)
    }

    // ---- pairing ----

    private val pairing = PairingRequest(
        hosts = listOf("10.0.0.1", "10.0.0.2"),
        port = 47820,
        code = "ABCD2345",
        fingerprint = FP.uppercase(),
        serverIdHint = "srv_hint",
        serverNameHint = "Rig (QR)",
    )

    @Test
    fun `pairing sends pair, saves credentials on paired and continues as a session`() = runTest {
        val h = harness()
        h.client.pair(pairing)
        h.settle()
        assertNull(h.client.server.value)
        h.transport.last.fail()
        h.settle()
        val conn = h.transport.last
        assertEquals("10.0.0.2", conn.endpoint.host)
        conn.open()
        h.settle()
        assertEquals(ConnectionStatus.Authenticating("10.0.0.2", pairing = true), h.status)
        assertEquals(listOf<ClientMsg>(ClientMsg.Pair("ABCD2345", "Pixel 8", "android 15", 1, "1.0.0")), conn.sent)

        conn.serverSend(ServerMsg.Paired("d_new", "tok_new", "srv_real", "Gaming Rig"))
        h.settle()
        val expected = ServerCredentials(
            serverId = "srv_real",
            serverName = "Gaming Rig",
            hosts = listOf("10.0.0.2", "10.0.0.1"),
            port = 47820,
            fingerprint = FP,
            deviceId = "d_new",
            token = "tok_new",
            pairedAtMs = testScheduler.currentTime,
        )
        assertEquals(listOf(expected), h.sink.saved)
        assertEquals(expected, h.client.server.value)
        assertEquals(listOf<DeckEvent>(DeckEvent.Paired(expected)), h.events)

        conn.serverSend(ServerMsg.Welcome("srv_real", "Gaming Rig", 1, "0.1.0", "d_new"))
        h.settle()
        assertEquals(ConnectionStatus.Connected("10.0.0.2", "Gaming Rig", null), h.status)
        assertEquals("no second save when nothing changed", 1, h.sink.saved.size)

        // Reconnects authenticate with the new token.
        conn.serverClose(1001)
        h.advance(500)
        h.transport.last.open()
        h.settle()
        assertEquals(listOf<ClientMsg>(ClientMsg.Hello("d_new", "tok_new", 1, "1.0.0")), h.transport.last.sent)
    }

    @Test
    fun `welcome before paired is ignored during pairing`() = runTest {
        val h = harness()
        h.client.pair(pairing)
        h.settle()
        h.transport.last.open()
        h.settle()
        h.transport.last.serverSend(welcome)
        h.settle()
        assertTrue(h.status is ConnectionStatus.Authenticating)
    }

    @Test
    fun `a snapshot right after paired counts as welcome`() = runTest {
        val h = harness()
        h.client.pair(pairing)
        h.settle()
        h.transport.last.open()
        h.settle()
        h.transport.last.serverSend(ServerMsg.Paired("d_new", "tok_new", "srv_real", "Gaming Rig"))
        h.transport.last.serverSend(TestData.snapshot(5, listOf(TestData.clip("a"))))
        h.settle()
        assertEquals(ConnectionStatus.Connected("10.0.0.1", "Gaming Rig", null), h.status)
        assertEquals(5L, h.client.library.value.version)
        assertTrue(h.client.send(ClientMsg.Play("a")))
    }

    @Test
    fun `rejected pairing codes stop with the server's reason`() = runTest {
        for (code in listOf(ErrorCode.InvalidPairingCode, ErrorCode.PairingExpired)) {
            val h = harness()
            h.client.pair(pairing)
            h.settle()
            h.transport.last.open()
            h.settle()
            h.transport.last.serverSend(ServerMsg.Error(code, "nope", null))
            h.transport.last.serverClose(4401)
            h.settle()
            assertEquals(ConnectionStatus.Stopped(StopReason.PairingRejected(code)), h.status)
            assertTrue(h.sink.saved.isEmpty())
        }
    }

    @Test
    fun `pairing gives up after the configured number of unreachable rounds`() = runTest {
        val h = harness()
        h.client.pair(pairing.copy(hosts = listOf("10.0.0.1")))
        h.settle()
        h.transport.last.fail(TransportFailure.Network("no route"))
        h.settle()
        assertEquals(ConnectionStatus.WaitingToReconnect(1, 500, "no route"), h.status)
        h.advance(500)
        h.transport.last.fail(TransportFailure.Network("no route"))
        h.settle()
        assertEquals(ConnectionStatus.WaitingToReconnect(2, 1000, "no route"), h.status)
        h.advance(1000)
        h.transport.last.fail(TransportFailure.Network("no route"))
        h.settle()
        assertEquals(ConnectionStatus.Stopped(StopReason.Unreachable("no route")), h.status)
        h.advance(60_000)
        assertEquals(3, h.transport.connections.size)
    }

    // ---- library sync ----

    @Test
    fun `deltas apply in order and a version gap requests one snapshot`() = runTest {
        val h = harness()
        val conn = h.connected()
        fun requests() = conn.sent.count { it == ClientMsg.RequestSnapshot }

        conn.serverSend(TestData.snapshot(1, listOf(TestData.clip("a"), TestData.clip("b")), listOf(TestData.page("p", "a", "b"))))
        conn.serverSend(ServerMsg.LibraryDelta(1, 2, upserts = listOf(TestData.clip("c")), deletes = listOf("a")))
        h.settle()
        assertEquals(2L, h.client.library.value.version)
        assertEquals(listOf("b", "c"), h.client.library.value.clips.keys.toList())
        assertEquals(0, requests())

        conn.serverSend(ServerMsg.LibraryDelta(5, 6))
        conn.serverSend(ServerMsg.LibraryDelta(6, 7))
        h.settle()
        assertEquals(1, requests())
        assertEquals(2L, h.client.library.value.version)
        assertTrue(h.client.library.value.awaitingSnapshot)

        conn.serverSend(TestData.snapshot(9, listOf(TestData.clip("z"))))
        h.settle()
        assertEquals(9L, h.client.library.value.version)
        assertFalse(h.client.library.value.awaitingSnapshot)

        conn.serverSend(ServerMsg.LibraryDelta(3, 4))
        h.settle()
        assertEquals(2, requests())
    }

    // ---- other events ----

    @Test
    fun `state and playback events update the flows`() = runTest {
        val h = harness()
        val conn = h.connected()
        conn.serverSend(ServerMsg.State.of(TestData.state))
        val t = testScheduler.currentTime
        conn.serverSend(ServerMsg.Playback("a", PlaybackState.Playing, 100, 1000))
        conn.serverSend(ServerMsg.Playback("b", PlaybackState.Queued, 0, 500))
        h.settle()
        assertEquals(TestData.state, h.client.deckState.value)
        val a = h.client.playback.value.getValue("a")
        assertEquals(ClipPlayback("a", PlaybackState.Playing, 100, 1000, t), a)
        assertEquals(0.5f, a.progressAt(t + 400), 1e-6f)
        assertEquals(setOf("a", "b"), h.client.playback.value.keys)

        conn.serverSend(ServerMsg.Playback("a", PlaybackState.Stopped, 1000, 1000))
        conn.serverSend(ServerMsg.Playback("unknown", PlaybackState.Stopped, 0, 0))
        h.settle()
        assertEquals(setOf("b"), h.client.playback.value.keys)
    }

    @Test
    fun `one-shot server events are forwarded`() = runTest {
        val h = harness()
        val conn = h.connected()
        conn.serverSend(ServerMsg.RateLimited("a", 1500))
        conn.serverSend(ServerMsg.ShowPage("favorites"))
        conn.serverSend(ServerMsg.PreviewData("r1", "a", "audio/wav", "UklGRg=="))
        conn.serverSend(ServerMsg.QueryResult("q1", listOf("a"), 1))
        conn.serverSend(ServerMsg.Error(ErrorCode.UnknownClip, "no such clip", "r2"))
        h.settle()
        assertEquals(
            listOf(
                DeckEvent.RateLimited("a", 1500),
                DeckEvent.ShowPage("favorites"),
                DeckEvent.Preview("r1", "a", "audio/wav", "UklGRg=="),
                DeckEvent.QueryResult("q1", listOf("a"), 1),
                DeckEvent.ServerError(ErrorCode.UnknownClip, "no such clip", "r2"),
            ),
            h.events,
        )
        assertTrue(h.status is ConnectionStatus.Connected)
    }

    @Test
    fun `unknown and malformed frames are ignored`() = runTest {
        val h = harness()
        val conn = h.connected()
        conn.serverSendRaw("""{"ev":"hologram","x":1}""")
        conn.serverSendRaw("not json")
        conn.serverSendRaw("""{"ev":"playback"}""")
        h.settle()
        assertTrue(h.status is ConnectionStatus.Connected)
        assertTrue(h.events.isEmpty())
        assertTrue(h.client.playback.value.isEmpty())
    }

    // ---- disconnect ----

    @Test
    fun `disconnect closes the socket and stays idle`() = runTest {
        val h = harness()
        val conn = h.connected()
        conn.serverSend(TestData.snapshot(4, listOf(TestData.clip("a"))))
        h.settle()
        h.client.disconnect()
        h.settle()
        assertEquals(ConnectionStatus.Idle, h.status)
        assertEquals(1000, conn.closedWith)
        assertNull(h.client.server.value)
        assertFalse(h.client.send(ClientMsg.Panic))
        h.advance(60_000)
        assertEquals(1, h.transport.connections.size)

        // Coming back to the same desktop keeps the cached library until the new snapshot arrives.
        h.client.connect(TestData.creds())
        h.settle()
        assertEquals(4L, h.client.library.value.version)
        assertEquals(2, h.transport.connections.size)
    }

    @Test
    fun `disconnect during backoff cancels the reconnect`() = runTest {
        val h = harness()
        h.connected().serverClose(1001)
        h.settle()
        h.client.disconnect()
        h.advance(60_000)
        assertEquals(ConnectionStatus.Idle, h.status)
        assertEquals(1, h.transport.connections.size)
    }

    // ---- policy helpers ----

    @Test
    fun `backoff doubles from half a second to eight seconds`() {
        val p = ReconnectPolicy()
        assertEquals(listOf(500L, 500L, 1000L, 2000L, 4000L, 8000L, 8000L, 8000L), (0..7).map { p.backoffFor(it) })
        assertEquals(8000L, p.backoffFor(10_000))
        assertEquals(300L, ReconnectPolicy(initialBackoffMs = 100, maxBackoffMs = 300).backoffFor(3))
    }

    @Test
    fun `playback progress extrapolates only while playing`() {
        val playing = ClipPlayback("a", PlaybackState.Playing, 0, 2000, receivedAtMs = 1000)
        assertEquals(0f, playing.progressAt(500), 0f)
        assertEquals(0.25f, playing.progressAt(1500), 1e-6f)
        assertEquals(1f, playing.progressAt(10_000), 0f)
        val queued = ClipPlayback("a", PlaybackState.Queued, 200, 2000, receivedAtMs = 1000)
        assertEquals(0.1f, queued.progressAt(5000), 1e-6f)
        assertEquals(0f, ClipPlayback("a", PlaybackState.Playing, 10, 0, 0).progressAt(100), 0f)
    }

    @Test
    fun `credentials never print the token`() {
        val s = TestData.creds(token = "super-secret").toString()
        assertFalse(s.contains("super-secret"))
        assertFalse(PairingRequest(listOf("h"), 1, "ABCD2345", FP).toString().contains("ABCD2345"))
    }
}
