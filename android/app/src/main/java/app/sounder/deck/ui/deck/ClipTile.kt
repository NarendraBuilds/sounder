package app.sounder.deck.ui.deck

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Repeat
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.TouchApp
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.sounder.deck.R
import app.sounder.deck.client.ClipPlayback
import app.sounder.deck.protocol.DeckClip
import app.sounder.deck.protocol.PlaybackMode
import app.sounder.deck.protocol.PlaybackState
import app.sounder.deck.ui.components.Haptics
import app.sounder.deck.ui.model.Formatting
import app.sounder.deck.ui.model.TileColors
import app.sounder.deck.ui.theme.StarGold

/**
 * One sound tile: emoji, name, color, duration, hotkey, favorite star and a progress ring while playing.
 *
 * Tap plays; hold-to-play clips send `play` on press and `release` on finger up (their quick-action menu is
 * behind the corner button, since long-press is the gesture itself). Other clips open the menu on long-press.
 */
@Composable
fun ClipTile(
    clip: DeckClip,
    playback: ClipPlayback?,
    previewing: Boolean,
    emojiSizeSp: Float,
    haptics: Haptics,
    onPlay: () -> Unit,
    onRelease: () -> Unit,
    onMenu: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val baseArgb = remember(clip.color) { TileColors.parseOrDefault(clip.color) }
    val base = Color(baseArgb)
    val background = Color(TileColors.darken(baseArgb, 0.45f))
    val textColor = Color.White
    val shape = RoundedCornerShape(14.dp)
    val hold = clip.playbackMode == PlaybackMode.HoldToPlay
    val currentPlay by rememberUpdatedState(onPlay)
    val currentRelease by rememberUpdatedState(onRelease)
    val duration = Formatting.duration(clip.durationMs)
    val description = stringResource(R.string.tile_description, clip.name, duration.ifEmpty { "-" })
    val playingLabel = stringResource(R.string.tile_playing)
    val menuLabel = stringResource(R.string.action_more)

    val gesture = if (hold) {
        Modifier.pointerInput(clip.id) {
            awaitEachGesture {
                awaitFirstDown(requireUnconsumed = false)
                haptics.tap()
                currentPlay()
                waitForUpOrCancellation()
                currentRelease()
            }
        }
    } else {
        Modifier.combinedClickable(
            onClick = {
                haptics.tap()
                onPlay()
            },
            onLongClick = {
                haptics.longPress()
                onMenu()
            },
            onLongClickLabel = menuLabel,
        )
    }

    Box(
        modifier
            .aspectRatio(1f)
            .clip(shape)
            .background(background)
            .border(if (playback != null || previewing) 2.dp else 1.dp, base.copy(alpha = if (playback != null) 1f else 0.5f), shape)
            .semantics(mergeDescendants = true) {
                contentDescription = description
                role = Role.Button
                if (playback != null) stateDescription = playingLabel
                if (hold) onClick(label = null) { currentPlay(); currentRelease(); true }
            }
            .then(gesture),
    ) {
        if (playback != null) ProgressRing(playback, base, Modifier.fillMaxSize().padding(6.dp))

        Text(
            text = clip.emoji.ifEmpty { "🔊" },
            fontSize = emojiSizeSp.sp,
            modifier = Modifier.align(Alignment.Center).padding(bottom = 12.dp),
        )

        // top row: favorite / duration, hotkey / mode
        Row(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp).align(Alignment.TopStart)) {
            if (clip.isFavorite) {
                Icon(
                    Icons.Filled.Star,
                    contentDescription = stringResource(R.string.tile_favorite),
                    tint = StarGold,
                    modifier = Modifier.size(14.dp),
                )
            }
            if (duration.isNotEmpty()) {
                Text(duration, fontSize = 10.sp, color = textColor.copy(alpha = 0.8f), modifier = Modifier.padding(start = 2.dp))
            }
            Box(Modifier.weight(1f))
            when (clip.playbackMode) {
                PlaybackMode.Loop -> Icon(Icons.Filled.Repeat, stringResource(R.string.tile_loop), Modifier.size(14.dp), tint = textColor)
                PlaybackMode.HoldToPlay -> Icon(Icons.Filled.TouchApp, stringResource(R.string.tile_hold), Modifier.size(14.dp), tint = textColor)
                else -> Unit
            }
        }
        val hotkey = Formatting.hotkey(clip.hotkey)
        if (hotkey.isNotEmpty()) {
            Text(
                hotkey,
                fontSize = 9.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                color = textColor.copy(alpha = 0.85f),
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .padding(top = 20.dp, end = 4.dp)
                    .clip(RoundedCornerShape(4.dp))
                    .background(Color.Black.copy(alpha = 0.35f))
                    .padding(horizontal = 3.dp, vertical = 1.dp),
            )
        }

        Text(
            text = clip.name,
            color = textColor,
            fontSize = 12.sp,
            lineHeight = 13.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.Center,
            style = MaterialTheme.typography.labelMedium,
            modifier = Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(horizontal = 4.dp, vertical = 5.dp),
        )

        if (hold) {
            IconButton(onClick = onMenu, modifier = Modifier.align(Alignment.BottomEnd).size(28.dp)) {
                Icon(Icons.Filled.MoreVert, menuLabel, tint = textColor.copy(alpha = 0.8f), modifier = Modifier.size(16.dp))
            }
        }
    }
}

/** Ring showing playback progress (extrapolated between the ~250 ms `playback` updates). */
@Composable
private fun ProgressRing(playback: ClipPlayback, color: Color, modifier: Modifier) {
    val progress by produceState(playback.progressAt(System.currentTimeMillis()), playback) {
        if (playback.state != PlaybackState.Playing) return@produceState
        while (true) {
            withFrameMillis { }
            value = playback.progressAt(System.currentTimeMillis())
        }
    }
    val queued = playback.state == PlaybackState.Queued
    Canvas(modifier) {
        val stroke = 4.dp.toPx()
        val d = size.minDimension - stroke
        val topLeft = Offset((size.width - d) / 2, (size.height - d) / 2)
        drawArc(
            color = Color.White.copy(alpha = 0.15f),
            startAngle = 0f,
            sweepAngle = 360f,
            useCenter = false,
            topLeft = topLeft,
            size = Size(d, d),
            style = Stroke(stroke),
        )
        drawArc(
            color = if (queued) color.copy(alpha = 0.5f) else color,
            startAngle = -90f,
            sweepAngle = if (queued) 360f else 360f * progress,
            useCenter = false,
            topLeft = topLeft,
            size = Size(d, d),
            style = Stroke(stroke, cap = StrokeCap.Round),
        )
    }
}
