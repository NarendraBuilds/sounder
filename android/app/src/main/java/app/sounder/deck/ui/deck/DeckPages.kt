package app.sounder.deck.ui.deck

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.material3.PrimaryScrollableTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.sounder.deck.R
import app.sounder.deck.client.ClipPlayback
import app.sounder.deck.library.LibraryState
import app.sounder.deck.protocol.DeckClip
import app.sounder.deck.protocol.DeckPage
import app.sounder.deck.ui.components.Haptics
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.launch

private const val BROWSE_KEY = "\u0000browse"

/** Pager over [tabs] plus a trailing local "Browse" tab (its index is `tabs.size`). */
@Composable
fun rememberDeckPagerState(tabs: List<DeckPage>): PagerState {
    val count by rememberUpdatedState(tabs.size + 1)
    return rememberPagerState { count }
}

/**
 * Desktop pages as scrollable tabs over a [HorizontalPager], followed by the Browse tab ([browse]).
 * `showPage` requests ([pageRequests]) scroll to the requested page.
 */
@Composable
fun DeckPages(
    pager: PagerState,
    tabs: List<DeckPage>,
    library: LibraryState,
    playback: Map<String, ClipPlayback>,
    previewingClipId: String?,
    preferredColumns: Int,
    haptics: Haptics,
    pageRequests: Flow<String>,
    onPlay: (DeckClip) -> Unit,
    onRelease: (DeckClip) -> Unit,
    onMenu: (DeckClip) -> Unit,
    browse: @Composable () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val currentTabs by rememberUpdatedState(tabs)
    LaunchedEffect(pager, pageRequests) {
        pageRequests.collect { id ->
            val i = currentTabs.indexOfFirst { it.id == id }
            if (i >= 0) pager.animateScrollToPage(i)
        }
    }
    val browseLabel = stringResource(R.string.deck_browse)
    val emptyText = stringResource(R.string.deck_page_empty)
    Column(Modifier.fillMaxSize()) {
        PrimaryScrollableTabRow(selectedTabIndex = pager.currentPage.coerceIn(0, tabs.size), edgePadding = 8.dp) {
            tabs.forEachIndexed { i, page ->
                Tab(
                    selected = pager.currentPage == i,
                    onClick = { scope.launch { pager.animateScrollToPage(i) } },
                    text = { Text(tabTitle(page), maxLines = 1, overflow = TextOverflow.Ellipsis) },
                )
            }
            Tab(
                selected = pager.currentPage == tabs.size,
                onClick = { scope.launch { pager.animateScrollToPage(tabs.size) } },
                text = { Text("🔎 $browseLabel", maxLines = 1) },
            )
        }
        HorizontalPager(
            state = pager,
            key = { i -> tabs.getOrNull(i)?.id ?: BROWSE_KEY },
            modifier = Modifier.weight(1f),
        ) { i ->
            val page = tabs.getOrNull(i)
            if (page == null) {
                browse()
            } else {
                TileGrid(
                    clips = library.clipsOf(page),
                    playback = playback,
                    previewingClipId = previewingClipId,
                    preferredColumns = preferredColumns,
                    haptics = haptics,
                    emptyText = emptyText,
                    onPlay = onPlay,
                    onRelease = onRelease,
                    onMenu = onMenu,
                )
            }
        }
    }
}

/** Tab label: emoji + title. */
fun tabTitle(page: DeckPage): String = if (page.emoji.isEmpty()) page.title else "${page.emoji} ${page.title}"
