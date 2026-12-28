package app.sounder.deck.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

/** Panic / destructive red (always the same, so PANIC is recognisable at a glance). */
val PanicRed: Color = Color(0xFFE53935)

/** Connected / gate-open green. */
val OkGreen: Color = Color(0xFF43A047)

/** Warning amber (reconnecting). */
val WarnAmber: Color = Color(0xFFFFB300)

/** Favorite star. */
val StarGold: Color = Color(0xFFFFD54F)

private val DeckDark = darkColorScheme(
    primary = Color(0xFF8C9BFF),
    onPrimary = Color(0xFF0B1170),
    primaryContainer = Color(0xFF2E3AA8),
    onPrimaryContainer = Color(0xFFDFE0FF),
    secondary = Color(0xFFC3C5DD),
    onSecondary = Color(0xFF2C2F42),
    secondaryContainer = Color(0xFF434659),
    onSecondaryContainer = Color(0xFFDFE1F9),
    tertiary = Color(0xFFFFB0CB),
    error = Color(0xFFFFB4AB),
    onError = Color(0xFF690005),
    errorContainer = Color(0xFF93000A),
    onErrorContainer = Color(0xFFFFDAD6),
    background = Color(0xFF101014),
    onBackground = Color(0xFFE4E1E6),
    surface = Color(0xFF101014),
    onSurface = Color(0xFFE4E1E6),
    surfaceVariant = Color(0xFF45464F),
    onSurfaceVariant = Color(0xFFC6C5D0),
    surfaceContainerLowest = Color(0xFF0B0B0F),
    surfaceContainerLow = Color(0xFF18181D),
    surfaceContainer = Color(0xFF1C1C21),
    surfaceContainerHigh = Color(0xFF26262C),
    surfaceContainerHighest = Color(0xFF313137),
    outline = Color(0xFF90909A),
    outlineVariant = Color(0xFF45464F),
)

private val DeckAmoled = DeckDark.copy(
    background = Color.Black,
    surface = Color.Black,
    surfaceContainerLowest = Color.Black,
    surfaceContainerLow = Color(0xFF0A0A0C),
    surfaceContainer = Color(0xFF0F0F12),
    surfaceContainerHigh = Color(0xFF16161A),
    surfaceContainerHighest = Color(0xFF1E1E23),
)

/** The app theme: always dark (deck on a stand), optionally pure black for AMOLED screens. */
@Composable
fun SounderDeckTheme(amoledBlack: Boolean = false, content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = if (amoledBlack) DeckAmoled else DeckDark, content = content)
}
