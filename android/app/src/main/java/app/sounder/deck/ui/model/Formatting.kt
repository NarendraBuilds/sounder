package app.sounder.deck.ui.model

import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToInt

/** Pure display formatting for tiles and controls. */
object Formatting {
    /** `0.8s`, `2.4s`, `12s`, `1:05` for a clip length. Empty for unknown (<= 0) lengths. */
    fun duration(ms: Long): String {
        if (ms <= 0) return ""
        if (ms < 10_000) {
            val tenths = ((ms + 50) / 100).coerceAtLeast(1)
            return if (tenths >= 100) "10s" else "${tenths / 10}.${tenths % 10}s"
        }
        val totalSeconds = ((ms + 500) / 1000)
        if (totalSeconds < 60) return "${totalSeconds}s"
        return "%d:%02d".format(Locale.ROOT, totalSeconds / 60, totalSeconds % 60)
    }

    /** `-3.5 dB`, `0 dB`, `+2 dB` (half-dB resolution). */
    fun decibels(db: Float): String {
        if (db.isNaN()) return "-- dB"
        val halves = (db * 2).roundToInt()
        val magnitude = abs(halves)
        val text = if (magnitude % 2 == 0) "${magnitude / 2}" else "${magnitude / 2}.5"
        val sign = when {
            halves > 0 -> "+"
            halves < 0 -> "-"
            else -> ""
        }
        return "$sign$text dB"
    }

    /**
     * A tile hotkey label shortened for display: `CommandOrControl+Alt+1` -> `Ctrl+Alt+1`.
     */
    fun hotkey(accelerator: String?): String {
        if (accelerator.isNullOrBlank()) return ""
        return accelerator.split('+').joinToString("+") { part ->
            when (part.trim().lowercase()) {
                "commandorcontrol", "cmdorctrl", "control", "ctrl" -> "Ctrl"
                "super", "meta", "command", "cmd" -> "Win"
                "option", "alt" -> "Alt"
                "shift" -> "Shift"
                else -> part.trim()
            }
        }
    }

    /** Clamp a volume to the deck slider range. */
    fun clampDb(db: Float): Float = if (db.isNaN()) MIN_DB else db.coerceIn(MIN_DB, MAX_DB)

    /** Lowest slider value (dB). */
    const val MIN_DB: Float = -60f

    /** Highest slider value (dB). */
    const val MAX_DB: Float = 6f
}
