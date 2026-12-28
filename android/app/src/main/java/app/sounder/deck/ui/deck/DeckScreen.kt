package app.sounder.deck.ui.deck

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.SwapVert
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.sounder.deck.R
import app.sounder.deck.client.ConnectionStatus
import app.sounder.deck.protocol.DeckClip
import app.sounder.deck.protocol.DeckPageKind
import app.sounder.deck.ui.DeckViewModel
import app.sounder.deck.ui.components.rememberHaptics
import app.sounder.deck.ui.components.statusColor
import app.sounder.deck.ui.components.statusText
import kotlinx.coroutines.launch

/** Which sheet the deck shows. */
private enum class DeckSheet { None, Volumes, Settings, Filters }

/** The deck: top bar, control strip with PANIC, page tabs + tile grids, sheets and dialogs. */
@Composable
fun DeckScreen(vm: DeckViewModel, snackbar: SnackbarHostState) {
    val status by vm.status.collectAsStateWithLifecycle()
    val library by vm.library.collectAsStateWithLifecycle()
    val state by vm.deckState.collectAsStateWithLifecycle()
    val playback by vm.playback.collectAsStateWithLifecycle()
    val previewing by vm.previewing.collectAsStateWithLifecycle()
    val prefs by vm.prefs.collectAsStateWithLifecycle()
    val server by vm.activeServer.collectAsStateWithLifecycle()
    val spec by vm.filter.collectAsStateWithLifecycle()
    val results by vm.browseClips.collectAsStateWithLifecycle()
    val reorder by vm.reorder.collectAsStateWithLifecycle()

    val haptics = rememberHaptics(prefs.haptics)
    val scope = rememberCoroutineScope()
    var sheet by rememberSaveable { mutableStateOf(DeckSheet.None) }
    var menuClipId by rememberSaveable { mutableStateOf<String?>(null) }
    val tabs = remember(library.pages) { library.pages.distinctBy { it.id } }
    val pager = rememberDeckPagerState(tabs)

    BackHandler {
        when {
            reorder != null -> vm.cancelReorder()
            else -> vm.leaveDeck()
        }
    }

    val serverName = server?.serverName?.ifEmpty { null }
        ?: (status as? ConnectionStatus.Connected)?.serverName
        ?: ""
    val onFavoritesPage = tabs.getOrNull(pager.currentPage)?.kind == DeckPageKind.Favorites
    val actions = ControlActions(
        onFx = vm::setFx,
        onPreset = vm::setPreset,
        onMicMuted = vm::setMicMuted,
        onStopAll = vm::stopAll,
        onPanic = {
            haptics.longPress()
            vm.panic()
        },
    )
    val onMenu: (DeckClip) -> Unit = { menuClipId = it.id }

    BoxWithConstraints(Modifier.fillMaxSize()) {
        val sideRail = maxWidth > maxHeight && maxWidth >= 560.dp
        Scaffold(
            snackbarHost = { SnackbarHost(snackbar) },
            topBar = {
                TopAppBar(
                    navigationIcon = {
                        IconButton(onClick = vm::leaveDeck) {
                            Icon(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.deck_back))
                        }
                    },
                    title = {
                        Column {
                            Text(
                                serverName.ifEmpty { stringResource(R.string.app_name) },
                                style = MaterialTheme.typography.titleMedium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Box(Modifier.size(8.dp).clip(CircleShape).background(statusColor(status)))
                                Spacer(Modifier.width(6.dp))
                                val profile = state?.activeProfileName?.ifEmpty { null }
                                Text(
                                    statusText(status) + (profile?.let { " · " + stringResource(R.string.deck_profile, it) } ?: ""),
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                    },
                    actions = {
                        if (onFavoritesPage && reorder == null) {
                            IconButton(onClick = vm::startReorder) {
                                Icon(Icons.Filled.SwapVert, stringResource(R.string.deck_reorder))
                            }
                        }
                        IconButton(onClick = { scope.launch { pager.animateScrollToPage(tabs.size) } }) {
                            Icon(Icons.Filled.Search, stringResource(R.string.deck_search))
                        }
                        IconButton(onClick = { sheet = DeckSheet.Volumes }) {
                            Icon(Icons.Filled.Tune, stringResource(R.string.deck_volumes))
                        }
                        IconButton(onClick = { sheet = DeckSheet.Settings }) {
                            Icon(Icons.Filled.Settings, stringResource(R.string.action_settings))
                        }
                    },
                )
            },
            bottomBar = {
                if (!sideRail) {
                    Surface(tonalElevation = 3.dp) {
                        ControlStrip(state, library.presets, actions, vertical = false, modifier = Modifier.navigationBarsPadding())
                    }
                }
            },
        ) { padding ->
            Row(Modifier.padding(padding).fillMaxSize()) {
                Column(Modifier.weight(1f)) {
                    ConnectionBanner(status, onRetryNow = vm::reconnectNow)
                    val draft = reorder
                    when {
                        draft != null -> ReorderList(
                            order = draft,
                            clips = library.clips,
                            onMove = vm::moveFavorite,
                            onNudge = vm::nudgeFavorite,
                            onDone = vm::commitReorder,
                            onCancel = vm::cancelReorder,
                        )
                        !library.hasSnapshot -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                            Text(
                                stringResource(R.string.deck_loading),
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        else -> DeckPages(
                            pager = pager,
                            tabs = tabs,
                            library = library,
                            playback = playback,
                            previewingClipId = previewing,
                            preferredColumns = prefs.columns,
                            haptics = haptics,
                            pageRequests = vm.pageRequests,
                            onPlay = vm::play,
                            onRelease = vm::release,
                            onMenu = onMenu,
                            browse = {
                                BrowseTab(
                                    library = library,
                                    spec = spec,
                                    results = results,
                                    playback = playback,
                                    previewingClipId = previewing,
                                    preferredColumns = prefs.columns,
                                    haptics = haptics,
                                    actions = BrowseActions(
                                        onSearch = vm::setSearch,
                                        onToggleFacet = vm::toggleFacet,
                                        onClearFacet = vm::clearFacet,
                                        onClearFacets = vm::clearFacets,
                                        onOpenFilters = { sheet = DeckSheet.Filters },
                                    ),
                                    onPlay = vm::play,
                                    onRelease = vm::release,
                                    onMenu = onMenu,
                                )
                            },
                        )
                    }
                }
                if (sideRail) {
                    VerticalDivider()
                    ControlStrip(state, library.presets, actions, vertical = true, modifier = Modifier.navigationBarsPadding())
                }
            }
        }
    }

    // ---- sheets & dialogs ----

    val menuClip = menuClipId?.let { library.clips[it] }
    if (menuClipId != null && menuClip == null) menuClipId = null
    if (menuClip != null) {
        TileMenuSheet(
            clip = menuClip,
            previewing = previewing == menuClip.id,
            onDismiss = { menuClipId = null },
            onPlay = { vm.play(menuClip) },
            onPreview = { vm.previewOnPhone(menuClip) },
            onToggleFavorite = { vm.toggleFavorite(menuClip) },
            onStop = { vm.stop(menuClip) },
        )
    }

    when (sheet) {
        DeckSheet.None -> Unit
        DeckSheet.Volumes -> VolumesSheet(state, onDismiss = { sheet = DeckSheet.None }, onVolume = vm::setVolume)
        DeckSheet.Settings -> SettingsSheet(
            prefs = prefs,
            server = server,
            onDismiss = { sheet = DeckSheet.None },
            onColumns = vm::setColumns,
            onKeepScreenOn = vm::setKeepScreenOn,
            onLockLandscape = vm::setLockLandscape,
            onAmoled = vm::setAmoledBlack,
            onHaptics = vm::setHaptics,
            onForgetServer = server?.let { s ->
                {
                    sheet = DeckSheet.None
                    vm.forgetServer(s)
                }
            },
        )
        DeckSheet.Filters -> FilterSheet(
            library = library,
            spec = spec,
            actions = BrowseActions(
                onSearch = vm::setSearch,
                onToggleFacet = vm::toggleFacet,
                onClearFacet = vm::clearFacet,
                onClearFacets = vm::clearFacets,
                onOpenFilters = {},
            ),
            onDismiss = { sheet = DeckSheet.None },
        )
    }

    val stopped = status as? ConnectionStatus.Stopped
    if (stopped != null) {
        StopReasonDialog(
            reason = stopped.reason,
            serverName = serverName,
            actions = StopActions(
                onPairAgain = { vm.repair(server) },
                onRetry = vm::retryConnect,
                onLeave = vm::leaveDeck,
            ),
        )
    }
}
