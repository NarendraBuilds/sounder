package app.sounder.deck.pairing

/** The one-time 8-character pairing code shown on the desktop (alphabet without ambiguous characters). */
object PairingCode {
    /** Characters the desktop uses for codes. */
    const val ALPHABET: String = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"

    /** Code length. */
    const val LENGTH: Int = 8

    /**
     * Normalize user input: uppercase, drop spaces and dashes. Returns `null` unless the result is exactly
     * [LENGTH] characters from [ALPHABET].
     */
    fun normalize(input: String): String? {
        val cleaned = buildString(input.length) {
            for (ch in input) {
                if (ch == ' ' || ch == '-' || ch == '\t') continue
                append(ch.uppercaseChar())
            }
        }
        if (cleaned.length != LENGTH) return null
        return cleaned.takeIf { s -> s.all { it in ALPHABET } }
    }

    /** Filter for a text field: keeps at most [LENGTH] valid characters, uppercased. */
    fun sanitizeTyping(input: String): String = buildString(LENGTH) {
        for (ch in input) {
            val up = ch.uppercaseChar()
            if (up in ALPHABET && length < LENGTH) append(up)
        }
    }
}
