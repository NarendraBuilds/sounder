package app.sounder.deck.ui.deck

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import app.sounder.deck.client.ClipPlayback
import app.sounder.deck.protocol.DeckClip
import app.sounder.deck.ui.components.Haptics
import app.sounder.deck.ui.model.GridSizing

/** Adaptive grid of [ClipTile]s. */
@Composable
fun TileGrid(
    clips: List<DeckClip>,
    playback: Map<String, ClipPlayback>,
    previewingClipId: String?,
    preferredColumns: Int,
    haptics: Haptics,
    emptyText: String,
    onPlay: (DeckClip) -> Unit,
    onRelease: (DeckClip) -> Unit,
    onMenu: (DeckClip) -> Unit,
    modifier: Modifier = Modifier,
) {
    // Lazy keys must be unique; a page listing a clip twice would otherwise crash the grid.
    val unique = remember(clips) { clips.distinctBy { it.id } }
    BoxWithConstraints(modifier.fillMaxSize()) {
        if (unique.isEmpty()) {
            Box(Modifier.fillMaxSize().padding(32.dp), contentAlignment = Alignment.Center) {
                Text(
                    emptyText,
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                )
            }
            return@BoxWithConstraints
        }
        val columns = GridSizing.columnsFor(maxWidth.value, preferredColumns)
        val emoji = GridSizing.emojiSizeSp(columns)
        LazyVerticalGrid(
            columns = GridCells.Fixed(columns),
            contentPadding = PaddingValues(10.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.fillMaxSize(),
        ) {
            items(unique, key = { it.id }) { clip ->
                ClipTile(
                    clip = clip,
                    playback = playback[clip.id],
                    previewing = previewingClipId == clip.id,
                    emojiSizeSp = emoji,
                    haptics = haptics,
                    onPlay = { onPlay(clip) },
                    onRelease = { onRelease(clip) },
                    onMenu = { onMenu(clip) },
                )
            }
        }
    }
}
