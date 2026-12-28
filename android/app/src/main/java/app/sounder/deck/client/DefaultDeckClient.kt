package app.sounder.deck.client

import app.sounder.deck.library.LibraryState
import app.sounder.deck.library.LibraryStore
import app.sounder.deck.protocol.ClientMsg
import app.sounder.deck.protocol.CloseCodes
import app.sounder.deck.protocol.DeckState
import app.sounder.deck.protocol.Decoded
import app.sounder.deck.protocol.ErrorCode
import app.sounder.deck.protocol.PROTOCOL_VERSION
import app.sounder.deck.protocol.PlaybackState
import app.sounder.deck.protocol.ProtocolCodec
import app.sounder.deck.protocol.ServerMsg
import app.sounder.deck.security.Fingerprint
import app.sounder.deck.transport.DeckTransport
import app.sounder.deck.transport.Endpoint
import app.sounder.deck.transport.TransportConnection
import app.sounder.deck.transport.TransportFailure
import app.sounder.deck.transport.TransportListener
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * The deck client state machine (docs/PROTOCOL.md §2–§4).
 *
 * All state lives in a single actor coroutine fed by [inputs]: public calls, transport callbacks and timers
 * are posted there and handled one at a time, so no locking is needed. Every connection attempt gets a new
 * generation number; callbacks and timers from older generations are ignored.
 *
 * Behaviour:
 *  * Hosts are tried in order (failover); a round that reaches no host is retried with exponential backoff
 *    ([ReconnectPolicy], 0.5 s -> 8 s), reset after `welcome`.
 *  * A pin mismatch ends the round without retrying ([StopReason.CertificateMismatch]).
 *  * Close 4401 -> [StopReason.NeedsPairing] / [StopReason.PairingRejected] (no reconnect loop);
 *    4403 or `revoked` -> credentials forgotten; 4426 -> [StopReason.UpdateRequired]; 1001/others -> reconnect.
 *  * `ping` every 5 s once authenticated; RTT from `pong`; silence > 15 s -> reconnect.
 *
 * @param clock milliseconds used for `ping.ts`, RTT and playback timestamps.
 */
class DefaultDeckClient(
    private val transport: DeckTransport,
    private val scope: CoroutineScope,
    private val identity: ClientIdentity,
    private val sink: CredentialSink,
    private val clock: () -> Long = System::currentTimeMillis,
    private val policy: ReconnectPolicy = ReconnectPolicy(),
    private val log: (String) -> Unit = {},
) : DeckClient {

    private val _status = MutableStateFlow<ConnectionStatus>(ConnectionStatus.Idle)
    private val _server = MutableStateFlow<ServerCredentials?>(null)
    private val _library = MutableStateFlow(LibraryState())
    private val _deckState = MutableStateFlow<DeckState?>(null)
    private val _playback = MutableStateFlow<Map<String, ClipPlayback>>(emptyMap())
    private val _events = MutableSharedFlow<DeckEvent>(extraBufferCapacity = 64, onBufferOverflow = BufferOverflow.DROP_OLDEST)

    override val status: StateFlow<ConnectionStatus> = _status.asStateFlow()
    override val server: StateFlow<ServerCredentials?> = _server.asStateFlow()
    override val library: StateFlow<LibraryState> = _library.asStateFlow()
    override val deckState: StateFlow<DeckState?> = _deckState.asStateFlow()
    override val playback: StateFlow<Map<String, ClipPlayback>> = _playback.asStateFlow()
    override val events: SharedFlow<DeckEvent> = _events.asSharedFlow()

    private sealed interface Session {
        val hosts: List<String>
        val port: Int
        val fingerprint: String
        val serverId: String

        data class Resume(val creds: ServerCredentials) : Session {
            override val hosts get() = creds.hosts
            override val port get() = creds.port
            override val fingerprint get() = creds.fingerprint
            override val serverId get() = creds.serverId
        }

        data class Pairing(val request: PairingRequest) : Session {
            override val hosts get() = request.hosts
            override val port get() = request.port
            override val fingerprint get() = request.fingerprint
            override val serverId get() = request.serverIdHint
        }
    }

    private enum class Phase { Idle, Connecting, Authenticating, Connected, Backoff, Stopped }

    private enum class TimerKind { Backoff, AuthTimeout, PingTick }

    private sealed interface Input {
        data class Start(val session: Session) : Input
        data object Stop : Input
        data object Retry : Input
        data class Opened(val gen: Long) : Input
        data class Text(val gen: Long, val text: String) : Input
        data class Closed(val gen: Long, val code: Int, val reason: String) : Input
        data class Failed(val gen: Long, val failure: TransportFailure) : Input
        data class Timer(val gen: Long, val kind: TimerKind) : Input
    }

    private val inputs = Channel<Input>(Channel.UNLIMITED)
    private val persistLock = Mutex()

    // ---- actor-confined state ----
    private var session: Session? = null
    private var phase = Phase.Idle
    private var gen = 0L
    private var conn: TransportConnection? = null
    private var roundHosts: List<String> = emptyList()
    private var hostIndex = 0
    private var failedRounds = 0
    private var roundPinMismatch: TransportFailure.PinMismatch? = null
    private var lastAuthError: ErrorCode? = null
    private var lastError: String? = null
    private var lastInboundAt = 0L
    private var libraryOwner: String? = null
    private var authJob: Job? = null
    private var pingJob: Job? = null
    private var backoffJob: Job? = null

    /** Set only while authenticated; read by [send] from any thread. */
    @Volatile
    private var liveConn: TransportConnection? = null

    init {
        scope.launch {
            for (input in inputs) {
                try {
                    handle(input)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: RuntimeException) {
                    // Defensive: a bug in one handler must not kill the actor.
                    log("deck client: unexpected error handling $input: $e")
                }
            }
        }
    }

    // ---- public API ----

    override fun connect(credentials: ServerCredentials) {
        inputs.trySend(Input.Start(Session.Resume(credentials)))
    }

    override fun pair(request: PairingRequest) {
        inputs.trySend(Input.Start(Session.Pairing(request)))
    }

    override fun disconnect() {
        inputs.trySend(Input.Stop)
    }

    override fun reconnectNow() {
        inputs.trySend(Input.Retry)
    }

    override fun send(msg: ClientMsg): Boolean {
        val c = liveConn ?: return false
        return c.send(ProtocolCodec.encode(msg))
    }

    // ---- actor ----

    private fun handle(input: Input) {
        when (input) {
            is Input.Start -> start(input.session)
            Input.Stop -> {
                teardown()
                session = null
                phase = Phase.Idle
                _server.value = null
                _status.value = ConnectionStatus.Idle
            }
            Input.Retry -> retry()
            is Input.Opened -> if (input.gen == gen && phase == Phase.Connecting) onOpened()
            is Input.Text -> if (input.gen == gen) onText(input.text)
            is Input.Closed -> if (input.gen == gen) onClosed(input.code, input.reason)
            is Input.Failed -> if (input.gen == gen) onFailed(input.failure)
            is Input.Timer -> if (input.gen == gen) onTimer(input.kind)
        }
    }

    private fun start(next: Session) {
        val current = session
        if (current is Session.Resume && next is Session.Resume && current.creds == next.creds &&
            phase in ACTIVE_PHASES
        ) {
            return // already connected or connecting to exactly this server
        }
        teardown()
        if (next.serverId.isEmpty() || next.serverId != libraryOwner || next is Session.Pairing) {
            _library.value = LibraryState()
            _deckState.value = null
            libraryOwner = next.serverId.ifEmpty { null }
        }
        session = next
        failedRounds = 0
        lastError = null
        _server.value = (next as? Session.Resume)?.creds

        val valid = next.hosts.isNotEmpty() &&
            next.port in 1..65535 &&
            Fingerprint.normalize(next.fingerprint) != null &&
            (next !is Session.Resume || next.creds.hasToken)
        if (!valid) {
            stop(StopReason.InvalidCredentials)
            return
        }
        startRound()
    }

    /** Skip the backoff delay. Stopped sessions are not restarted (that needs an explicit connect/pair). */
    private fun retry() {
        if (session != null && phase == Phase.Backoff) startRound()
    }

    private fun startRound() {
        val s = session ?: return
        backoffJob?.cancel()
        roundHosts = s.hosts
        hostIndex = 0
        roundPinMismatch = null
        tryCurrentHost()
    }

    private fun tryCurrentHost() {
        val s = session ?: return
        val host = roundHosts[hostIndex]
        gen++
        val g = gen
        phase = Phase.Connecting
        lastAuthError = null
        _status.value = ConnectionStatus.Connecting(host, failedRounds)
        conn = transport.open(Endpoint(host, s.port), s.fingerprint, listenerFor(g))
    }

    private fun listenerFor(g: Long) = object : TransportListener {
        override fun onOpen() {
            inputs.trySend(Input.Opened(g))
        }

        override fun onText(text: String) {
            inputs.trySend(Input.Text(g, text))
        }

        override fun onClosed(code: Int, reason: String) {
            inputs.trySend(Input.Closed(g, code, reason))
        }

        override fun onFailure(failure: TransportFailure) {
            inputs.trySend(Input.Failed(g, failure))
        }
    }

    private fun onOpened() {
        val s = session ?: return
        val c = conn ?: return
        phase = Phase.Authenticating
        lastInboundAt = clock()
        _status.value = ConnectionStatus.Authenticating(currentHost(), s is Session.Pairing)
        val first: ClientMsg = when (s) {
            is Session.Resume -> ClientMsg.Hello(s.creds.deviceId, s.creds.token, PROTOCOL_VERSION, identity.appVersion)
            is Session.Pairing -> ClientMsg.Pair(
                pairingCode = s.request.code,
                deviceName = identity.deviceName,
                platform = identity.platform,
                proto = PROTOCOL_VERSION,
                appVersion = identity.appVersion,
            )
        }
        c.send(ProtocolCodec.encode(first))
        val g = gen
        authJob?.cancel()
        authJob = scope.launch {
            delay(policy.authTimeoutMs)
            inputs.send(Input.Timer(g, TimerKind.AuthTimeout))
        }
    }

    private fun onText(text: String) {
        if (phase != Phase.Authenticating && phase != Phase.Connected) return
        lastInboundAt = clock()
        when (val d = ProtocolCodec.decodeServer(text)) {
            is Decoded.Message -> onMessage(d.msg)
            is Decoded.Unknown -> log("deck client: ignoring unknown event '${d.tag}'")
            is Decoded.Malformed -> log("deck client: ignoring malformed frame: ${d.reason}")
        }
    }

    private fun onMessage(msg: ServerMsg) {
        if (phase == Phase.Authenticating && (msg is ServerMsg.LibrarySnapshot || msg is ServerMsg.State)) {
            // The server only sends library/state to authenticated sessions. Tolerate a server that goes
            // straight from `paired` to the snapshot without a `welcome`.
            (session as? Session.Resume)?.let { onAuthenticated(it, it.creds.serverName) }
        }
        when (msg) {
            is ServerMsg.Paired -> onPaired(msg)
            is ServerMsg.Welcome -> onWelcome(msg)
            is ServerMsg.Error -> when (msg.code) {
                ErrorCode.Unauthorized, ErrorCode.InvalidPairingCode, ErrorCode.PairingExpired,
                ErrorCode.ProtocolMismatch,
                -> lastAuthError = msg.code
                else -> _events.tryEmit(DeckEvent.ServerError(msg.code, msg.message, msg.requestId))
            }
            is ServerMsg.Pong -> {
                val st = _status.value
                val rtt = clock() - msg.ts
                if (phase == Phase.Connected && st is ConnectionStatus.Connected && rtt in 0..MAX_PLAUSIBLE_RTT_MS) {
                    _status.value = st.copy(rttMs = rtt)
                }
            }
            is ServerMsg.LibrarySnapshot, is ServerMsg.LibraryDelta -> {
                val r = LibraryStore.reduce(_library.value, msg)
                _library.value = r.state
                if (r.requestSnapshot) conn?.send(ProtocolCodec.encode(ClientMsg.RequestSnapshot))
            }
            is ServerMsg.Playback -> {
                val map = _playback.value
                _playback.value = if (msg.state == PlaybackState.Stopped) {
                    if (msg.clipId in map) map - msg.clipId else map
                } else {
                    map + (msg.clipId to ClipPlayback(msg.clipId, msg.state, msg.posMs, msg.durMs, clock()))
                }
            }
            is ServerMsg.State -> _deckState.value = msg.toDeckState()
            is ServerMsg.QueryResult -> _events.tryEmit(DeckEvent.QueryResult(msg.requestId, msg.clipIds, msg.total))
            is ServerMsg.PreviewData ->
                _events.tryEmit(DeckEvent.Preview(msg.requestId, msg.clipId, msg.mime, msg.dataB64))
            is ServerMsg.RateLimited -> _events.tryEmit(DeckEvent.RateLimited(msg.clipId, msg.retryAfterMs))
            is ServerMsg.ShowPage -> _events.tryEmit(DeckEvent.ShowPage(msg.pageId))
            ServerMsg.Revoked -> revoke()
        }
    }

    private fun onPaired(msg: ServerMsg.Paired) {
        val s = session as? Session.Pairing ?: return
        val req = s.request
        val creds = ServerCredentials(
            serverId = msg.serverId,
            serverName = msg.serverName.ifEmpty { req.serverNameHint.ifEmpty { currentHost() } },
            hosts = preferHost(req.hosts, currentHost()),
            port = req.port,
            fingerprint = Fingerprint.normalize(req.fingerprint) ?: req.fingerprint,
            deviceId = msg.deviceId,
            token = msg.token,
            pairedAtMs = clock(),
        )
        session = Session.Resume(creds)
        libraryOwner = creds.serverId
        _server.value = creds
        persist { sink.save(creds) }
        _events.tryEmit(DeckEvent.Paired(creds))
    }

    private fun onWelcome(msg: ServerMsg.Welcome) {
        if (phase != Phase.Authenticating) return
        val s = session as? Session.Resume ?: return // a pairing session must see `paired` first
        onAuthenticated(s, msg.serverName)
    }

    /** `welcome` (or an implicit one): start the ping loop and remember the host that worked. */
    private fun onAuthenticated(s: Session.Resume, serverName: String) {
        authJob?.cancel()
        phase = Phase.Connected
        failedRounds = 0
        lastError = null
        liveConn = conn
        _library.value = LibraryStore.resetRequest(_library.value)

        val host = currentHost()
        val updated = s.creds.copy(
            serverName = serverName.ifEmpty { s.creds.serverName },
            hosts = preferHost(s.creds.hosts, host),
        )
        if (updated != s.creds) {
            session = Session.Resume(updated)
            _server.value = updated
            persist { sink.save(updated) }
        }
        _status.value = ConnectionStatus.Connected(host, updated.serverName, null)

        val g = gen
        pingJob?.cancel()
        pingJob = scope.launch {
            while (isActive) {
                inputs.send(Input.Timer(g, TimerKind.PingTick))
                delay(policy.pingIntervalMs)
            }
        }
    }

    private fun onClosed(code: Int, reason: String) {
        conn = null
        val wasPairing = session is Session.Pairing
        when (code) {
            CloseCodes.UNAUTHORIZED ->
                stop(if (wasPairing) StopReason.PairingRejected(lastAuthError) else StopReason.NeedsPairing)
            CloseCodes.REVOKED -> revoke()
            CloseCodes.PROTOCOL_MISMATCH -> stop(StopReason.UpdateRequired)
            else -> {
                lastError = "closed by server ($code${if (reason.isNotEmpty()) ": $reason" else ""})"
                connectionLost()
            }
        }
    }

    private fun onFailed(failure: TransportFailure) {
        conn = null
        val message = when (failure) {
            is TransportFailure.Network -> failure.message
            is TransportFailure.PinMismatch -> "certificate mismatch"
            TransportFailure.InvalidPin -> "invalid fingerprint"
        }
        lastError = message
        if (failure is TransportFailure.InvalidPin) {
            stop(StopReason.InvalidCredentials)
            return
        }
        if (phase == Phase.Connecting) {
            if (failure is TransportFailure.PinMismatch) roundPinMismatch = failure
            hostIndex++
            if (hostIndex < roundHosts.size) {
                tryCurrentHost()
            } else {
                val mismatch = roundPinMismatch
                if (mismatch != null) {
                    stop(StopReason.CertificateMismatch(mismatch.expected, mismatch.actual))
                } else {
                    scheduleReconnect()
                }
            }
        } else {
            connectionLost()
        }
    }

    private fun onTimer(kind: TimerKind) {
        when (kind) {
            TimerKind.Backoff -> if (phase == Phase.Backoff) startRound()
            TimerKind.AuthTimeout -> if (phase == Phase.Authenticating) {
                lastError = "no welcome from server"
                conn?.cancel()
                conn = null
                connectionLost()
            }
            TimerKind.PingTick -> if (phase == Phase.Connected) {
                val now = clock()
                if (now - lastInboundAt > policy.silenceTimeoutMs) {
                    lastError = "server stopped responding"
                    conn?.cancel()
                    conn = null
                    connectionLost()
                } else {
                    conn?.send(ProtocolCodec.encode(ClientMsg.Ping(now)))
                }
            }
        }
    }

    /** An open connection dropped: reconnect (the next round starts with the last good host). */
    private fun connectionLost() {
        cancelTimers()
        liveConn = null
        _playback.value = emptyMap()
        scheduleReconnect()
    }

    private fun scheduleReconnect() {
        val s = session ?: return
        failedRounds++
        if (s is Session.Pairing && failedRounds >= policy.maxPairingRounds) {
            stop(StopReason.Unreachable(lastError.orEmpty()))
            return
        }
        val delayMs = policy.backoffFor(failedRounds)
        gen++
        val g = gen
        phase = Phase.Backoff
        _status.value = ConnectionStatus.WaitingToReconnect(failedRounds, delayMs, lastError)
        backoffJob?.cancel()
        backoffJob = scope.launch {
            delay(delayMs)
            inputs.send(Input.Timer(g, TimerKind.Backoff))
        }
    }

    private fun revoke() {
        val id = session?.serverId.orEmpty()
        if (id.isNotEmpty()) persist { sink.forget(id) }
        _server.value = null
        session = null
        stop(StopReason.Revoked)
    }

    private fun stop(reason: StopReason) {
        teardown()
        phase = Phase.Stopped
        _status.value = ConnectionStatus.Stopped(reason)
    }

    /** Close any connection, cancel timers and invalidate pending callbacks. */
    private fun teardown() {
        gen++
        cancelTimers()
        backoffJob?.cancel()
        backoffJob = null
        liveConn = null
        conn?.close(CloseCodes.NORMAL, "client disconnect")
        conn = null
        _playback.value = emptyMap()
    }

    private fun cancelTimers() {
        authJob?.cancel()
        authJob = null
        pingJob?.cancel()
        pingJob = null
    }

    private fun currentHost(): String = roundHosts.getOrNull(hostIndex).orEmpty()

    private fun persist(block: suspend () -> Unit) {
        scope.launch {
            persistLock.withLock {
                try {
                    block()
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    log("deck client: failed to persist credentials: $e")
                }
            }
        }
    }

    private companion object {
        val ACTIVE_PHASES = setOf(Phase.Connecting, Phase.Authenticating, Phase.Connected, Phase.Backoff)

        /** Pongs claiming a larger RTT (or a negative one, after a clock jump) are ignored. */
        const val MAX_PLAUSIBLE_RTT_MS = 60_000L

        /** [hosts] with [host] moved to the front (if present). */
        fun preferHost(hosts: List<String>, host: String): List<String> =
            if (host.isEmpty() || hosts.firstOrNull() == host || host !in hosts) hosts else listOf(host) + (hosts - host)
    }
}
