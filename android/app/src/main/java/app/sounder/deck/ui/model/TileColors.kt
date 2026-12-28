package app.sounder.deck.ui.model

/** Parsing and adjusting the `#rrggbb` clip colors sent by the desktop, as packed ARGB ints. */
object TileColors {
    /** Fallback tile color (the desktop default `#5b6cff`). */
    const val DEFAULT_ARGB: Int = 0xFF5B6CFF.toInt()

    /** Parse `#rgb`, `#rrggbb` or `#aarrggbb` (the `#` is optional); null for anything else. */
    fun parse(color: String?): Int? {
        val s = color?.trim()?.removePrefix("#") ?: return null
        if (s.isEmpty() || s.any { Character.digit(it, 16) < 0 }) return null
        return when (s.length) {
            3 -> {
                val r = Character.digit(s[0], 16) * 17
                val g = Character.digit(s[1], 16) * 17
                val b = Character.digit(s[2], 16) * 17
                argb(0xFF, r, g, b)
            }
            6 -> (0xFF000000 or s.toLong(16)).toInt()
            8 -> s.toLong(16).toInt()
            else -> null
        }
    }

    /** [parse] with the default color as fallback. */
    fun parseOrDefault(color: String?): Int = parse(color) ?: DEFAULT_ARGB

    /** Mix [argb] towards black by [amount] (0..1), keeping alpha. Used for tile backgrounds on a dark theme. */
    fun darken(argb: Int, amount: Float): Int {
        val k = 1f - amount.coerceIn(0f, 1f)
        return argb(
            (argb ushr 24) and 0xFF,
            (((argb shr 16) and 0xFF) * k).toInt(),
            (((argb shr 8) and 0xFF) * k).toInt(),
            ((argb and 0xFF) * k).toInt(),
        )
    }

    /** Relative luminance (0..1, sRGB) for choosing readable text. */
    fun luminance(argb: Int): Double {
        fun channel(c: Int): Double {
            val v = c / 255.0
            return if (v <= 0.03928) v / 12.92 else Math.pow((v + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * channel((argb shr 16) and 0xFF) +
            0.7152 * channel((argb shr 8) and 0xFF) +
            0.0722 * channel(argb and 0xFF)
    }

    /** True if dark text reads better than white on [argb]. */
    fun prefersDarkText(argb: Int): Boolean = luminance(argb) > 0.45

    private fun argb(a: Int, r: Int, g: Int, b: Int): Int = (a shl 24) or (r shl 16) or (g shl 8) or b
}
