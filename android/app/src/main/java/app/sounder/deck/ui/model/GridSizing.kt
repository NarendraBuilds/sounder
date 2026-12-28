package app.sounder.deck.ui.model

import app.sounder.deck.data.DeckPrefs
import kotlin.math.roundToInt

/**
 * Adaptive tile grid: the user picks the column count for a phone in portrait (2–6); wider windows
 * (landscape, tablets, foldables) scale it up so tiles keep roughly the same size.
 */
object GridSizing {
    /** Width (dp) the preferred column count is designed for (a typical phone in portrait). */
    const val REFERENCE_WIDTH_DP: Float = 400f

    /** Never more columns than this, however wide the window. */
    const val MAX_ADAPTIVE_COLUMNS: Int = 12

    /** Columns for a window [widthDp] wide with the user's [preferredColumns]. */
    fun columnsFor(widthDp: Float, preferredColumns: Int): Int {
        val preferred = preferredColumns.coerceIn(DeckPrefs.MIN_COLUMNS, DeckPrefs.MAX_COLUMNS)
        if (widthDp.isNaN() || widthDp <= REFERENCE_WIDTH_DP * 1.2f) return preferred
        val scaled = (preferred * widthDp / REFERENCE_WIDTH_DP).roundToInt()
        return scaled.coerceIn(preferred, MAX_ADAPTIVE_COLUMNS)
    }

    /** Emoji size (sp) for tiles in a grid of [columns] columns. */
    fun emojiSizeSp(columns: Int): Float = when {
        columns <= 2 -> 44f
        columns == 3 -> 36f
        columns == 4 -> 30f
        columns == 5 -> 26f
        else -> 22f
    }
}
