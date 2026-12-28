package app.sounder.deck.ui.deck

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.AutoFixHigh
import androidx.compose.material.icons.filled.Mic
import androidx.compose.material.icons.filled.MicOff
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledTonalIconToggleButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.sounder.deck.R
import app.sounder.deck.protocol.DeckPreset
import app.sounder.deck.protocol.DeckState
import app.sounder.deck.ui.theme.OkGreen
import app.sounder.deck.ui.theme.PanicRed

/** Callbacks of the always-visible control strip. */
data class ControlActions(
    val onFx: (Boolean) -> Unit,
    val onPreset: (String) -> Unit,
    val onMicMuted: (Boolean) -> Unit,
    val onStopAll: () -> Unit,
    val onPanic: () -> Unit,
)

/**
 * FX toggle, preset picker, mic mute (with gate indicator), Stop all and a big red PANIC that is always visible
 * (it sits outside the scrolling part). [vertical] lays it out as a side rail for landscape.
 */
@Composable
fun ControlStrip(
    state: DeckState?,
    presets: List<DeckPreset>,
    actions: ControlActions,
    vertical: Boolean,
    modifier: Modifier = Modifier,
) {
    if (vertical) {
        Column(
            modifier.padding(8.dp).width(148.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            PanicButton(actions.onPanic, Modifier.fillMaxWidth().height(64.dp))
            Column(
                Modifier.weight(1f).verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                StopAllButton(actions.onStopAll, Modifier.fillMaxWidth())
                FxChip(state, actions.onFx)
                MicToggle(state, actions.onMicMuted)
                PresetPicker(state, presets, actions.onPreset, Modifier.fillMaxWidth())
            }
        }
    } else {
        Row(
            modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(
                Modifier.weight(1f).horizontalScroll(rememberScrollState()),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                FxChip(state, actions.onFx)
                PresetPicker(state, presets, actions.onPreset)
                MicToggle(state, actions.onMicMuted)
                StopAllButton(actions.onStopAll)
            }
            Spacer(Modifier.width(6.dp))
            PanicButton(actions.onPanic, Modifier.height(48.dp))
        }
    }
}

@Composable
private fun FxChip(state: DeckState?, onFx: (Boolean) -> Unit) {
    val on = state?.fxEnabled == true
    FilterChip(
        selected = on,
        onClick = { onFx(!on) },
        enabled = state != null,
        label = { Text(stringResource(R.string.deck_fx)) },
        leadingIcon = { Icon(Icons.Filled.AutoFixHigh, null, Modifier.size(18.dp)) },
    )
}

@Composable
private fun PresetPicker(state: DeckState?, presets: List<DeckPreset>, onPreset: (String) -> Unit, modifier: Modifier = Modifier) {
    var open by remember { mutableStateOf(false) }
    val current = presets.firstOrNull { it.id == state?.presetId }
    val label = current?.let { "${it.emoji} ${it.name}".trim() } ?: stringResource(R.string.deck_no_preset)
    val desc = stringResource(R.string.deck_preset)
    Box(modifier) {
        OutlinedButton(
            onClick = { open = true },
            enabled = presets.isNotEmpty(),
            modifier = Modifier.semantics { contentDescription = "$desc: $label" },
        ) {
            Text(label, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
            Icon(Icons.Filled.ArrowDropDown, null)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            for (p in presets) {
                DropdownMenuItem(
                    text = {
                        Text(
                            "${p.emoji} ${p.name}".trim(),
                            fontWeight = if (p.id == state?.presetId) FontWeight.Bold else FontWeight.Normal,
                        )
                    },
                    onClick = {
                        open = false
                        onPreset(p.id)
                    },
                )
            }
        }
    }
}

@Composable
private fun MicToggle(state: DeckState?, onMicMuted: (Boolean) -> Unit) {
    val muted = state?.micMuted == true
    val gateOpen = state?.gateOpen == true && !muted
    Box {
        FilledTonalIconToggleButton(
            checked = muted,
            onCheckedChange = { onMicMuted(it) },
            enabled = state != null,
        ) {
            Icon(
                if (muted) Icons.Filled.MicOff else Icons.Filled.Mic,
                stringResource(if (muted) R.string.deck_mic_unmute else R.string.deck_mic_mute),
                tint = if (muted) PanicRed else MaterialTheme.colorScheme.onSurface,
            )
        }
        if (gateOpen) {
            Box(
                Modifier
                    .align(Alignment.TopEnd)
                    .padding(6.dp)
                    .size(9.dp)
                    .clip(CircleShape)
                    .background(OkGreen)
                    .semantics { contentDescription = "gate" },
            )
        }
    }
}

@Composable
private fun StopAllButton(onStopAll: () -> Unit, modifier: Modifier = Modifier) {
    OutlinedButton(onClick = onStopAll, modifier = modifier) {
        Icon(Icons.Filled.Stop, null, Modifier.size(18.dp))
        Spacer(Modifier.width(4.dp))
        Text(stringResource(R.string.deck_stop_all), maxLines = 1)
    }
}

@Composable
private fun PanicButton(onPanic: () -> Unit, modifier: Modifier = Modifier) {
    val desc = stringResource(R.string.deck_panic_description)
    Button(
        onClick = onPanic,
        colors = ButtonDefaults.buttonColors(containerColor = PanicRed, contentColor = Color.White),
        modifier = modifier.semantics { contentDescription = desc },
    ) {
        Text(stringResource(R.string.deck_panic), fontWeight = FontWeight.Black, fontSize = 18.sp, letterSpacing = 1.sp)
    }
}
