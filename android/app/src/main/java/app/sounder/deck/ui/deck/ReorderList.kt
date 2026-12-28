package app.sounder.deck.ui.deck

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.DragHandle
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import app.sounder.deck.R
import app.sounder.deck.protocol.DeckClip

private val ROW_HEIGHT = 60.dp

/**
 * Favorites reorder mode: drag a row by its handle (or use the arrows), then Done sends `reorderFavorites`.
 *
 * Dragging swaps the row with its neighbour every time it crosses half a row, so the list order is always the
 * draft order and no index bookkeeping against the lazy layout is needed.
 */
@Composable
fun ReorderList(
    order: List<String>,
    clips: Map<String, DeckClip>,
    onMove: (from: Int, to: Int) -> Unit,
    onNudge: (clipId: String, delta: Int) -> Unit,
    onDone: () -> Unit,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(stringResource(R.string.deck_reorder), style = MaterialTheme.typography.titleMedium)
                Text(
                    stringResource(R.string.deck_reorder_hint),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            TextButton(onClick = onCancel) { Text(stringResource(R.string.action_cancel)) }
            Button(onClick = onDone) { Text(stringResource(R.string.action_done)) }
        }
        HorizontalDivider()
        LazyColumn(Modifier.weight(1f)) {
            itemsIndexed(order, key = { _, id -> id }) { index, id ->
                ReorderRow(
                    clip = clips[id],
                    clipId = id,
                    index = index,
                    count = order.size,
                    onMove = onMove,
                    onNudge = onNudge,
                )
            }
        }
    }
}

@Composable
private fun ReorderRow(
    clip: DeckClip?,
    clipId: String,
    index: Int,
    count: Int,
    onMove: (Int, Int) -> Unit,
    onNudge: (String, Int) -> Unit,
) {
    var offset by remember { mutableFloatStateOf(0f) }
    var dragging by remember { mutableStateOf(false) }
    val currentIndex by rememberUpdatedState(index)
    val currentCount by rememberUpdatedState(count)
    val currentMove by rememberUpdatedState(onMove)
    val rowPx = with(LocalDensity.current) { ROW_HEIGHT.toPx() }
    val dragLabel = stringResource(R.string.deck_drag)

    Row(
        Modifier
            .zIndex(if (dragging) 1f else 0f)
            .graphicsLayer { translationY = offset }
            .fillMaxWidth()
            .height(ROW_HEIGHT)
            .background(if (dragging) MaterialTheme.colorScheme.surfaceVariant else MaterialTheme.colorScheme.surface)
            .padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            Icons.Filled.DragHandle,
            dragLabel,
            modifier = Modifier
                .size(40.dp)
                .padding(8.dp)
                .pointerInput(clipId) {
                    detectVerticalDragGestures(
                        onDragStart = { dragging = true },
                        onDragEnd = {
                            dragging = false
                            offset = 0f
                        },
                        onDragCancel = {
                            dragging = false
                            offset = 0f
                        },
                    ) { change, dy ->
                        change.consume()
                        offset += dy
                        val i = currentIndex
                        if (offset > rowPx / 2 && i < currentCount - 1) {
                            currentMove(i, i + 1)
                            offset -= rowPx
                        } else if (offset < -rowPx / 2 && i > 0) {
                            currentMove(i, i - 1)
                            offset += rowPx
                        }
                    }
                },
        )
        Spacer(Modifier.width(4.dp))
        Text(clip?.emoji?.ifEmpty { null } ?: "🔊", fontSize = 22.sp)
        Spacer(Modifier.width(10.dp))
        Text(
            clip?.name ?: clipId,
            style = MaterialTheme.typography.bodyLarge,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        IconButton(onClick = { onNudge(clipId, -1) }, enabled = index > 0) {
            Icon(Icons.Filled.KeyboardArrowUp, stringResource(R.string.deck_move_up))
        }
        IconButton(onClick = { onNudge(clipId, 1) }, enabled = index < count - 1) {
            Icon(Icons.Filled.KeyboardArrowDown, stringResource(R.string.deck_move_down))
        }
    }
}
