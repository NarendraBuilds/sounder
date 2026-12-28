package app.sounder.deck.ui

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider.AndroidViewModelFactory.Companion.APPLICATION_KEY
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import app.sounder.deck.SounderDeckApp
import app.sounder.deck.audio.PreviewPlayback
import app.sounder.deck.audio.PreviewResult
import app.sounder.deck.client.ClipPlayback
import app.sounder.deck.client.ConnectionStatus
import app.sounder.deck.client.DeckClient
import app.sounder.deck.client.DeckEvent
import app.sounder.deck.client.PairingRequest
import app.sounder.deck.client.ServerCredentials
import app.sounder.deck.client.StopReason
import app.sounder.deck.data.DeckPrefs
import app.sounder.deck.data.SettingsRepository
import app.sounder.deck.discovery.DiscoveredServer
import app.sounder.deck.filter.FacetFilter
import app.sounder.deck.filter.FilterSpec
import app.sounder.deck.library.LibraryState
import app.sounder.deck.pairing.ManualEntry
import app.sounder.deck.pairing.PairingUri
import app.sounder.deck.pairing.PairingUriResult
import app.sounder.deck.protocol.ClientMsg
import app.sounder.deck.protocol.DeckClip
import app.sounder.deck.protocol.DeckState
import app.sounder.deck.protocol.PlaybackMode
import app.sounder.deck.protocol.VolumeTarget
import app.sounder.deck.security.Fingerprint
import app.sounder.deck.transport.CertificateProbe
import app.sounder.deck.transport.Endpoint
import app.sounder.deck.transport.ProbeResult
import app.sounder.deck.ui.model.Formatting
import app.sounder.deck.ui.model.Reorder
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch

/**
 * Screen state and user intents for the whole app (servers, pairing, deck). Commands go through [DeckClient];
 * persistence through [SettingsRepository].
 */
class DeckViewModel(
    private val client: DeckClient,
    private val settings: SettingsRepository,
    private val probe: CertificateProbe,
    private val discovery: () -> Flow<List<DiscoveredServer>>,
    private val networkChanges: Flow<Any>,
    private val preview: PreviewPlayback,
    private val clock: () -> Long = System::currentTimeMillis,
) : ViewModel() {

    // ---- exposed state ----

    private val _screen = MutableStateFlow(Screen.Servers)

    /** Current destination. */
    val screen: StateFlow<Screen> = _screen.asStateFlow()

    private val _pairing = MutableStateFlow<PairingUi>(PairingUi.Hidden)

    /** Pairing dialog flow. */
    val pairing: StateFlow<PairingUi> = _pairing.asStateFlow()

    private val _messages = Channel<UiMessage>(capacity = 16, onBufferOverflow = BufferOverflow.DROP_OLDEST)

    /** One-shot snackbar messages (buffered until the UI collects them; each is delivered once). */
    val messages: Flow<UiMessage> = _messages.receiveAsFlow()

    private val _pageRequests = MutableSharedFlow<String>(extraBufferCapacity = 4)

    /** `showPage` requests from the desktop (page ids). */
    val pageRequests: SharedFlow<String> = _pageRequests.asSharedFlow()

    /** Connection status. */
    val status: StateFlow<ConnectionStatus> = client.status


    /** Library mirror. */
    val library: StateFlow<LibraryState> = client.library

    /** Desktop state (FX, preset, mic, volumes, profile). */
    val deckState: StateFlow<DeckState?> = client.deckState

    /** Playing clips. */
    val playback: StateFlow<Map<String, ClipPlayback>> = client.playback

    /** Clip previewing on the phone. */
    val previewing: StateFlow<String?> = preview.playingClipId

    /** Saved servers. */
    val servers: StateFlow<List<ServerCredentials>> =
        settings.servers.stateIn(viewModelScope, SharingStarted.Eagerly, emptyList())

    /** UI preferences. */
    val prefs: StateFlow<DeckPrefs> = settings.prefs.stateIn(viewModelScope, SharingStarted.Eagerly, DeckPrefs())

    private val _activeServerId = MutableStateFlow<String?>(null)

    /** Saved credentials of the server the deck screen shows (null once forgotten, e.g. after `revoked`). */
    val activeServer: StateFlow<ServerCredentials?> =
        combine(_activeServerId, servers) { id, list -> list.firstOrNull { it.serverId == id } }
            .stateIn(viewModelScope, SharingStarted.Eagerly, null)

    private val _localNetworkGranted = MutableStateFlow(true)
    private val _foreground = MutableStateFlow(true)

    /** Servers found via mDNS (only while the servers screen is visible and the app is in the foreground). */
    val discovered: StateFlow<List<DiscoveredServer>> =
        combine(_screen, _localNetworkGranted, _foreground) { s, granted, fg -> s == Screen.Servers && granted && fg }
            .distinctUntilChanged()
            .flatMapLatest { on -> if (on) discovery() else flowOf(emptyList()) }
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(STOP_TIMEOUT_MS), emptyList())

    private val _filter = MutableStateFlow(FilterSpec())

    /** Browse-tab search and facet selection. */
    val filter: StateFlow<FilterSpec> = _filter.asStateFlow()

    /** Browse-tab results (all clips, filtered locally). */
    val browseClips: StateFlow<List<DeckClip>> = combine(client.library, _filter) { lib, spec ->
        FacetFilter.apply(lib.allClipsByName, FacetFilter.pruneHidden(lib.taxonomy, spec), lib.taxonomy)
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(STOP_TIMEOUT_MS), emptyList())

    private val _reorder = MutableStateFlow<List<String>?>(null)

    /** Favorites order being edited (null when not in reorder mode). */
    val reorder: StateFlow<List<String>?> = _reorder.asStateFlow()

    // ---- internal ----

    /** Server the deck screen shows (kept while backgrounded so it can reconnect). */
    private var activeServerId: String?
        get() = _activeServerId.value
        set(value) {
            _activeServerId.value = value
        }
    private val foreground: Boolean get() = _foreground.value
    private var autoConnectDone = false
    private var probeJob: Job? = null
    private val pendingPreviews = HashMap<String, String>()
    private var previewSeq = 0
    private val lastVolumeSentAt = HashMap<VolumeTarget, Long>()

    init {
        viewModelScope.launch { client.events.collect(::onEvent) }
        viewModelScope.launch { client.status.collect(::onStatus) }
        viewModelScope.launch { networkChanges.collect { client.reconnectNow() } }
        viewModelScope.launch { autoConnect() }
        viewModelScope.launch { learnHosts() }
        viewModelScope.launch {
            // Keep the reorder draft consistent with server-side favorite changes.
            client.library.collect { lib ->
                val draft = _reorder.value ?: return@collect
                val fav = lib.favoritesPage?.clipIds
                _reorder.value = if (fav == null) null else Reorder.reconcile(draft, fav.filter { it in lib.clips })
            }
        }
    }

    // ---- lifecycle ----

    /**
     * Activity started: reconnect the deck if it was open. A stopped client (re-pair / update / revoked prompt)
     * is left alone so returning to the app does not hammer the desktop with refused credentials.
     */
    fun onForeground() {
        _foreground.value = true
        val id = activeServerId ?: return
        if (_screen.value != Screen.Deck || client.status.value is ConnectionStatus.Stopped) return
        viewModelScope.launch {
            val creds = servers.value.firstOrNull { it.serverId == id }
                ?: settings.currentServers().firstOrNull { it.serverId == id }
            if (creds != null && foreground && activeServerId == id) client.connect(creds)
        }
    }

    /** Activity stopped: close the connection (the desktop shows the deck as offline) and stop previews. */
    fun onBackground() {
        _foreground.value = false
        preview.stop()
        if (_pairing.value is PairingUi.InProgress) return // let an in-flight pairing finish
        if (_screen.value == Screen.Deck && client.status.value !is ConnectionStatus.Stopped) client.disconnect()
    }

    /** Result of the Android 17 local network permission request. */
    fun setLocalNetworkGranted(granted: Boolean) {
        _localNetworkGranted.value = granted
    }

    // ---- navigation & servers ----

    /** Open the deck for a saved server. */
    fun openServer(server: ServerCredentials) {
        _pairing.value = PairingUi.Hidden
        activeServerId = server.serverId
        _screen.value = Screen.Deck
        _filter.value = FilterSpec()
        _reorder.value = null
        client.connect(server)
        viewModelScope.launch { settings.setLastServer(server.serverId) }
    }

    /** Leave the deck (disconnects). */
    fun leaveDeck() {
        client.disconnect()
        preview.stop()
        activeServerId = null
        _reorder.value = null
        _screen.value = Screen.Servers
        viewModelScope.launch { settings.setLastServer(null) }
    }

    /** Forget a saved server. */
    fun forgetServer(server: ServerCredentials) {
        if (activeServerId == server.serverId) leaveDeck()
        viewModelScope.launch { settings.forget(server.serverId) }
    }

    /** Retry after a stop (e.g. certificate mismatch fixed on the desktop). */
    fun retryConnect() {
        val id = activeServerId ?: return
        servers.value.firstOrNull { it.serverId == id }?.let { client.connect(it) }
    }

    /** Skip the reconnect backoff ("Retry now" in the connection banner). */
    fun reconnectNow() = client.reconnectNow()

    /** Open the QR scanner. */
    fun openScanner() {
        _pairing.value = PairingUi.Hidden
        _screen.value = Screen.Scanner
    }

    /** Close the scanner. */
    fun closeScanner() {
        if (_screen.value == Screen.Scanner) _screen.value = Screen.Servers
    }

    /** A discovered server was tapped: open it if paired, otherwise prefill the manual form. */
    fun onDiscoveredTapped(d: DiscoveredServer) {
        val paired = d.serverId?.let { id -> servers.value.firstOrNull { it.serverId == id && it.hasToken } }
        if (paired != null) {
            openServer(paired.copy(hosts = (paired.hosts + d.hosts).distinct()))
            return
        }
        _pairing.value = PairingUi.Manual(
            ManualForm(
                hosts = d.hosts.joinToString(", "),
                port = d.port.toString(),
                serverName = d.name,
                serverId = d.serverId.orEmpty(),
                fingerprintPrefix = d.fingerprintPrefix,
            ),
        )
    }

    /** "Pair again" for a server whose credentials stopped working: manual form with its hosts. */
    fun repair(server: ServerCredentials?) {
        leaveDeck()
        _pairing.value = PairingUi.Manual(
            ManualForm(
                hosts = server?.hosts?.joinToString(", ").orEmpty(),
                port = server?.port?.toString().orEmpty(),
                serverName = server?.serverName.orEmpty(),
                serverId = server?.serverId.orEmpty(),
            ),
        )
    }

    // ---- pairing ----

    /** Open an empty manual pairing form. */
    fun startManualPairing() {
        _pairing.value = PairingUi.Manual(ManualForm())
    }

    /** Update the manual form as the user types. */
    fun updateManualForm(form: ManualForm) {
        val cur = _pairing.value
        if (cur is PairingUi.Manual) _pairing.value = PairingUi.Manual(form.copy(problems = emptySet()))
    }

    /** Validate the form and fetch the server fingerprint (TOFU). */
    fun submitManualForm() {
        val form = (_pairing.value as? PairingUi.Manual)?.form ?: return
        when (val r = ManualEntry.validate(form.hosts, form.port, form.code)) {
            is ManualEntry.Result.Invalid -> _pairing.value = PairingUi.Manual(form.copy(problems = r.problems))
            is ManualEntry.Result.Ok -> probeFingerprint(form, r.entry)
        }
    }

    private fun probeFingerprint(form: ManualForm, entry: ManualEntry.Valid) {
        _pairing.value = PairingUi.Probing(form)
        probeJob?.cancel()
        probeJob = viewModelScope.launch {
            when (val result = probe.probe(entry.hosts.map { Endpoint(it, entry.port) })) {
                is ProbeResult.Fingerprint -> {
                    if (_pairing.value !is PairingUi.Probing) return@launch
                    val prefix = form.fingerprintPrefix
                    _pairing.value = PairingUi.ConfirmFingerprint(
                        form = form,
                        entry = entry.copy(hosts = listOf(result.endpoint.host) + (entry.hosts - result.endpoint.host)),
                        host = result.endpoint.host,
                        fingerprint = result.sha256,
                        prefixMismatch = prefix != null && !Fingerprint.matchesShort(result.sha256, prefix),
                    )
                }
                is ProbeResult.Unreachable -> if (_pairing.value is PairingUi.Probing) {
                    _pairing.value = PairingUi.ProbeFailed(form, result.message)
                }
            }
        }
    }

    /** The user confirmed the fingerprint matches the desktop: pair. */
    fun confirmFingerprint() {
        val c = _pairing.value as? PairingUi.ConfirmFingerprint ?: return
        startPairing(
            PairingRequest(
                hosts = c.entry.hosts,
                port = c.entry.port,
                code = c.entry.code,
                fingerprint = c.fingerprint,
                serverIdHint = c.form.serverId,
                serverNameHint = c.form.serverName,
            ),
            displayName = c.form.serverName.ifEmpty { c.host },
            retryForm = c.form.copy(code = ""),
        )
    }

    /** Back from an error/confirmation to the form. */
    fun backToManualForm() {
        val form = when (val p = _pairing.value) {
            is PairingUi.ConfirmFingerprint -> p.form
            is PairingUi.ProbeFailed -> p.form
            is PairingUi.Probing -> p.form
            is PairingUi.Failed -> p.retryForm ?: ManualForm()
            else -> ManualForm()
        }
        probeJob?.cancel()
        _pairing.value = PairingUi.Manual(form)
    }

    /** Close any pairing dialog (cancels an in-flight pairing). */
    fun dismissPairing() {
        probeJob?.cancel()
        if (_pairing.value is PairingUi.InProgress) client.disconnect()
        _pairing.value = PairingUi.Hidden
    }

    /** A QR code was scanned. Returns true if it was a valid pairing URI (the scanner then closes). */
    fun onQrScanned(raw: String): Boolean {
        if (!PairingUri.looksLikePairingUri(raw)) return false
        return when (val r = PairingUri.parse(raw)) {
            is PairingUriResult.Ok -> {
                _screen.value = Screen.Servers
                startPairing(r.payload.toRequest(), r.payload.serverName, retryForm = null)
                true
            }
            is PairingUriResult.Invalid -> {
                _messages.trySend(UiMessage.InvalidPairingLink(r.error))
                false
            }
        }
    }

    /** A `sounder://pair` deep link was opened: ask before pairing. */
    fun onPairingLink(raw: String) {
        when (val r = PairingUri.parse(raw)) {
            is PairingUriResult.Ok -> {
                autoConnectDone = true // the link wins over auto-connect
                if (_screen.value == Screen.Deck) leaveDeck()
                _screen.value = Screen.Servers
                _pairing.value = PairingUi.ConfirmLink(r.payload)
            }
            is PairingUriResult.Invalid -> _messages.trySend(UiMessage.InvalidPairingLink(r.error))
        }
    }

    /** The user accepted a deep-link pairing. */
    fun confirmLink() {
        val p = (_pairing.value as? PairingUi.ConfirmLink)?.payload ?: return
        startPairing(p.toRequest(), p.serverName, retryForm = null)
    }

    private fun startPairing(request: PairingRequest, displayName: String, retryForm: ManualForm?) {
        pairingRetryForm = retryForm
        _pairing.value = PairingUi.InProgress(displayName)
        client.pair(request)
    }

    private var pairingRetryForm: ManualForm? = null

    private fun app.sounder.deck.protocol.PairingPayload.toRequest() = PairingRequest(
        hosts = hosts,
        port = port,
        code = code,
        fingerprint = certSha256,
        serverIdHint = serverId,
        serverNameHint = serverName,
    )

    // ---- deck commands ----

    /** Tile tapped (or pressed, for hold-to-play). */
    fun play(clip: DeckClip) = sendOrWarn(ClientMsg.Play(clip.id))

    /** Finger lifted from a hold-to-play tile. */
    fun release(clip: DeckClip) {
        if (clip.playbackMode == PlaybackMode.HoldToPlay) client.send(ClientMsg.Release(clip.id))
    }

    /** Stop one clip. */
    fun stop(clip: DeckClip) = sendOrWarn(ClientMsg.Stop(clip.id))

    /** Stop all clips. */
    fun stopAll() = sendOrWarn(ClientMsg.StopAll)

    /** PANIC: stop everything and bypass FX. */
    fun panic() = sendOrWarn(ClientMsg.Panic)

    /** Voice FX on/off. */
    fun setFx(enabled: Boolean) = sendOrWarn(ClientMsg.SetFx(enabled))

    /** Switch voice preset. */
    fun setPreset(presetId: String) = sendOrWarn(ClientMsg.SetPreset(presetId))

    /** Mute/unmute the mic. */
    fun setMicMuted(muted: Boolean) = sendOrWarn(ClientMsg.SetMicMuted(muted))

    /** Toggle a clip's favorite flag. */
    fun toggleFavorite(clip: DeckClip) = sendOrWarn(ClientMsg.ToggleFavorite(clip.id))

    /**
     * Set a volume. While dragging ([final] false) updates are throttled to one per [VOLUME_THROTTLE_MS];
     * the final value is always sent.
     */
    fun setVolume(target: VolumeTarget, db: Float, final: Boolean) {
        val now = clock()
        val last = lastVolumeSentAt[target] ?: Long.MIN_VALUE
        if (!final && last != Long.MIN_VALUE && now - last < VOLUME_THROTTLE_MS) return
        lastVolumeSentAt[target] = now
        client.send(ClientMsg.SetVolume(target, Formatting.clampDb(db)))
    }

    /** Ask the desktop for a preview of [clip] and play it on the phone. */
    fun previewOnPhone(clip: DeckClip) {
        if (previewing.value == clip.id) {
            preview.stop()
            return
        }
        val id = "pv-${++previewSeq}"
        pendingPreviews.clear() // only the latest request matters
        pendingPreviews[id] = clip.id
        if (!client.send(ClientMsg.Preview(id, clip.id))) {
            pendingPreviews.remove(id)
            _messages.trySend(UiMessage.NotConnected)
        }
    }

    /** Stop the phone-side preview. */
    fun stopPreview() = preview.stop()

    // ---- search & filters ----

    /** Browse search text. */
    fun setSearch(text: String) {
        _filter.value = _filter.value.copy(text = text)
    }

    /** Toggle one facet value. */
    fun toggleFacet(facet: String, value: String) {
        _filter.value = FacetFilter.pruneHidden(library.value.taxonomy, _filter.value.toggle(facet, value))
    }

    /** Clear one facet. */
    fun clearFacet(facet: String) {
        _filter.value = _filter.value.clear(facet)
    }

    /** Clear all facet selections. */
    fun clearFacets() {
        _filter.value = _filter.value.clearFacets()
    }

    // ---- favorites reorder ----

    /** Enter reorder mode for the favorites page. */
    fun startReorder() {
        val fav = library.value.favoritesPage ?: return
        _reorder.value = fav.clipIds.filter { it in library.value.clips }.distinct()
    }

    /** Drag move within the draft. */
    fun moveFavorite(from: Int, to: Int) {
        _reorder.value = _reorder.value?.let { Reorder.move(it, from, to) }
    }

    /** Arrow-button move within the draft. */
    fun nudgeFavorite(clipId: String, delta: Int) {
        _reorder.value = _reorder.value?.let { Reorder.nudge(it, clipId, delta) }
    }

    /** Send the new order (`reorderFavorites`) and leave reorder mode. */
    fun commitReorder() {
        val draft = _reorder.value ?: return
        val original = library.value.favoritesPage?.clipIds?.filter { it in library.value.clips }?.distinct()
        _reorder.value = null
        if (draft == original) return
        if (client.send(ClientMsg.ReorderFavorites(draft))) {
            _messages.trySend(UiMessage.FavoritesReordered)
        } else {
            _messages.trySend(UiMessage.NotConnected)
        }
    }

    /** Leave reorder mode without sending. */
    fun cancelReorder() {
        _reorder.value = null
    }

    // ---- settings ----

    /** Portrait column count (2–6). */
    fun setColumns(n: Int) = launchSetting { settings.setColumns(n) }

    /** Keep the screen on in the deck. */
    fun setKeepScreenOn(on: Boolean) = launchSetting { settings.setKeepScreenOn(on) }

    /** Landscape lock in the deck. */
    fun setLockLandscape(on: Boolean) = launchSetting { settings.setLockLandscape(on) }

    /** AMOLED black theme. */
    fun setAmoledBlack(on: Boolean) = launchSetting { settings.setAmoledBlack(on) }

    /** Haptics on tap. */
    fun setHaptics(on: Boolean) = launchSetting { settings.setHaptics(on) }

    private fun launchSetting(block: suspend () -> Unit) {
        viewModelScope.launch { block() }
    }

    // ---- client callbacks ----

    private fun onEvent(e: DeckEvent) {
        when (e) {
            is DeckEvent.Paired -> {
                pairingRetryForm = null
                _pairing.value = PairingUi.Hidden
                activeServerId = e.credentials.serverId
                _screen.value = Screen.Deck
                _filter.value = FilterSpec()
                viewModelScope.launch { settings.setLastServer(e.credentials.serverId) }
                _messages.trySend(UiMessage.Paired(e.credentials.serverName))
                if (!foreground) client.disconnect()
            }
            is DeckEvent.RateLimited -> {
                val name = library.value.clips[e.clipId]?.name ?: e.clipId
                _messages.trySend(UiMessage.RateLimited(name, e.retryAfterMs))
            }
            is DeckEvent.ShowPage -> _pageRequests.tryEmit(e.pageId)
            is DeckEvent.Preview -> {
                val clipId = pendingPreviews.remove(e.requestId) ?: return
                viewModelScope.launch {
                    if (preview.play(clipId, e.dataB64) != PreviewResult.Playing) {
                        _messages.trySend(UiMessage.PreviewFailed)
                    }
                }
            }
            is DeckEvent.QueryResult -> Unit // browse filters locally
            is DeckEvent.ServerError -> {
                if (e.requestId != null) pendingPreviews.remove(e.requestId)
                _messages.trySend(UiMessage.ServerError(e.code, e.message))
            }
        }
    }

    private fun onStatus(s: ConnectionStatus) {
        val p = _pairing.value
        if (p is PairingUi.InProgress) {
            when (s) {
                is ConnectionStatus.Stopped -> _pairing.value = PairingUi.Failed(s.reason, pairingRetryForm)
                is ConnectionStatus.WaitingToReconnect -> if (!p.retrying) _pairing.value = p.copy(retrying = true)
                else -> Unit
            }
        }
        if (s is ConnectionStatus.Stopped && s.reason == StopReason.Revoked) {
            // Credentials are already forgotten by the client; the deck shows the revoked dialog.
            viewModelScope.launch { settings.setLastServer(null) }
        }
    }

    private fun sendOrWarn(msg: ClientMsg) {
        if (!client.send(msg)) _messages.trySend(UiMessage.NotConnected)
    }

    private suspend fun autoConnect() {
        val p = settings.prefs.first()
        val list = settings.servers.first()
        if (autoConnectDone) return
        autoConnectDone = true
        val target = list.firstOrNull { it.serverId == p.lastServerId && it.hasToken } ?: return
        if (_screen.value == Screen.Servers && _pairing.value == PairingUi.Hidden) openServer(target)
    }

    /** Remember new addresses of paired servers seen via mDNS (DHCP changes). */
    private suspend fun learnHosts() {
        discovered.collect { found ->
            val saved = servers.value
            for (d in found) {
                val id = d.serverId ?: continue
                val s = saved.firstOrNull { it.serverId == id } ?: continue
                for (h in d.hosts) if (h !in s.hosts) settings.addHost(id, h)
            }
        }
    }

    /** View model wiring. */
    companion object {
        private const val STOP_TIMEOUT_MS = 5_000L

        /** Minimum spacing of `setVolume` while dragging a slider. */
        const val VOLUME_THROTTLE_MS: Long = 50

        /** Factory using the [SounderDeckApp] container. */
        val Factory = viewModelFactory {
            initializer {
                val c = (this[APPLICATION_KEY] as SounderDeckApp).container
                DeckViewModel(
                    client = c.client,
                    settings = c.settings,
                    probe = c.probe,
                    discovery = { c.discovery.servers() },
                    networkChanges = c.network.availability(),
                    preview = c.preview,
                )
            }
        }
    }
}
