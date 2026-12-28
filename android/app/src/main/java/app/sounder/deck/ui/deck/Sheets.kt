package app.sounder.deck.ui.deck

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.selection.toggleable
import androidx.compose.ui.semantics.Role
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Headphones
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.outlined.StarBorder
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.sounder.deck.R
import app.sounder.deck.client.ServerCredentials
import app.sounder.deck.data.DeckPrefs
import app.sounder.deck.protocol.DeckClip
import app.sounder.deck.protocol.DeckState
import app.sounder.deck.protocol.VolumeTarget
import app.sounder.deck.security.Fingerprint
import app.sounder.deck.ui.model.Formatting
import app.sounder.deck.ui.theme.PanicRed
import app.sounder.deck.ui.theme.StarGold

/** Long-press quick actions for a tile. */
@Composable
fun TileMenuSheet(
    clip: DeckClip,
    previewing: Boolean,
    onDismiss: () -> Unit,
    onPlay: () -> Unit,
    onPreview: () -> Unit,
    onToggleFavorite: () -> Unit,
    onStop: () -> Unit,
) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.navigationBarsPadding().padding(bottom = 8.dp)) {
            Row(Modifier.padding(horizontal = 20.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(clip.emoji.ifEmpty { "🔊" }, fontSize = 32.sp)
                Spacer(Modifier.width(12.dp))
                Column {
                    Text(clip.name, style = MaterialTheme.typography.titleMedium)
                    val meta = listOfNotNull(
                        Formatting.duration(clip.durationMs).ifEmpty { null },
                        Formatting.hotkey(clip.hotkey).ifEmpty { null },
                    ).joinToString(" · ")
                    if (meta.isNotEmpty()) {
                        Text(meta, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
            HorizontalDivider()
            MenuRow(Icons.Filled.PlayArrow, stringResource(R.string.tile_menu_play)) { onPlay(); onDismiss() }
            MenuRow(
                Icons.Filled.Headphones,
                stringResource(if (previewing) R.string.tile_menu_stop_preview else R.string.tile_menu_preview),
            ) { onPreview(); onDismiss() }
            MenuRow(
                if (clip.isFavorite) Icons.Filled.Star else Icons.Outlined.StarBorder,
                stringResource(if (clip.isFavorite) R.string.tile_menu_favorite_remove else R.string.tile_menu_favorite_add),
                tint = StarGold,
            ) { onToggleFavorite(); onDismiss() }
            MenuRow(Icons.Filled.Stop, stringResource(R.string.tile_menu_stop)) { onStop(); onDismiss() }
        }
    }
}

@Composable
private fun MenuRow(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    label: String,
    tint: androidx.compose.ui.graphics.Color? = null,
    onClick: () -> Unit,
) {
    ListItem(
        headlineContent = { Text(label) },
        leadingContent = { Icon(icon, null, tint = tint ?: MaterialTheme.colorScheme.onSurfaceVariant) },
        modifier = Modifier.fillMaxWidth().clickable(onClick = onClick),
    )
}

/** Soundboard / voice / monitor volumes. */
@Composable
fun VolumesSheet(
    state: DeckState?,
    onDismiss: () -> Unit,
    onVolume: (VolumeTarget, Float, Boolean) -> Unit,
) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.navigationBarsPadding().padding(horizontal = 20.dp).padding(bottom = 16.dp)) {
            Text(stringResource(R.string.deck_volumes), style = MaterialTheme.typography.titleLarge)
            Spacer(Modifier.height(8.dp))
            VolumeSlider(stringResource(R.string.volume_soundboard), state?.soundboardDb, VolumeTarget.Soundboard, onVolume)
            VolumeSlider(stringResource(R.string.volume_voice), state?.voiceDb, VolumeTarget.Voice, onVolume)
            VolumeSlider(stringResource(R.string.volume_monitor), state?.monitorDb, VolumeTarget.Monitor, onVolume)
        }
    }
}

@Composable
private fun VolumeSlider(label: String, serverDb: Float?, target: VolumeTarget, onVolume: (VolumeTarget, Float, Boolean) -> Unit) {
    var dragging by remember { mutableStateOf(false) }
    var local by remember { mutableFloatStateOf(Formatting.clampDb(serverDb ?: 0f)) }
    val shown = if (dragging || serverDb == null) local else Formatting.clampDb(serverDb)
    Column(Modifier.padding(vertical = 6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(label, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            Text(Formatting.decibels(shown), style = MaterialTheme.typography.bodyMedium, fontFamily = FontFamily.Monospace)
        }
        Slider(
            value = shown,
            onValueChange = {
                dragging = true
                local = it
                onVolume(target, it, false)
            },
            onValueChangeFinished = {
                dragging = false
                onVolume(target, local, true)
            },
            valueRange = Formatting.MIN_DB..Formatting.MAX_DB,
            enabled = serverDb != null,
        )
    }
}

/** Deck preferences plus server info. */
@Composable
fun SettingsSheet(
    prefs: DeckPrefs,
    server: ServerCredentials?,
    onDismiss: () -> Unit,
    onColumns: (Int) -> Unit,
    onKeepScreenOn: (Boolean) -> Unit,
    onLockLandscape: (Boolean) -> Unit,
    onAmoled: (Boolean) -> Unit,
    onHaptics: (Boolean) -> Unit,
    onForgetServer: (() -> Unit)?,
) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            Modifier.navigationBarsPadding().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 16.dp),
        ) {
            Text(stringResource(R.string.settings_title), style = MaterialTheme.typography.titleLarge)
            Spacer(Modifier.height(12.dp))
            var cols by remember(prefs.columns) { mutableIntStateOf(prefs.columns) }
            Text(stringResource(R.string.settings_columns, cols), style = MaterialTheme.typography.bodyLarge)
            Slider(
                value = cols.toFloat(),
                onValueChange = { cols = it.toInt().coerceIn(DeckPrefs.MIN_COLUMNS, DeckPrefs.MAX_COLUMNS) },
                onValueChangeFinished = { onColumns(cols) },
                valueRange = DeckPrefs.MIN_COLUMNS.toFloat()..DeckPrefs.MAX_COLUMNS.toFloat(),
                steps = DeckPrefs.MAX_COLUMNS - DeckPrefs.MIN_COLUMNS - 1,
            )
            Text(
                stringResource(R.string.settings_columns_hint),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(8.dp))
            SwitchRow(stringResource(R.string.settings_keep_screen_on), prefs.keepScreenOn, onKeepScreenOn)
            SwitchRow(stringResource(R.string.settings_lock_landscape), prefs.lockLandscape, onLockLandscape)
            SwitchRow(stringResource(R.string.settings_amoled), prefs.amoledBlack, onAmoled)
            SwitchRow(stringResource(R.string.settings_haptics), prefs.haptics, onHaptics)
            if (server != null) {
                HorizontalDivider(Modifier.padding(vertical = 12.dp))
                Text(stringResource(R.string.settings_server), style = MaterialTheme.typography.titleMedium)
                Text(server.serverName, style = MaterialTheme.typography.bodyLarge)
                Text(
                    server.hosts.joinToString(", ") + " · " + server.port,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Text(
                    stringResource(R.string.settings_fingerprint, Fingerprint.short(server.fingerprint)),
                    style = MaterialTheme.typography.bodySmall,
                    fontFamily = FontFamily.Monospace,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (onForgetServer != null) {
                    TextButton(onClick = onForgetServer) {
                        Icon(Icons.Filled.Delete, null, tint = PanicRed)
                        Spacer(Modifier.width(8.dp))
                        Text(stringResource(R.string.settings_forget_server), color = PanicRed)
                    }
                }
            }
        }
    }
}

@Composable
private fun SwitchRow(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .toggleable(value = checked, role = Role.Switch, onValueChange = onChange)
            .padding(vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(label, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
        Switch(checked = checked, onCheckedChange = null)
    }
}
