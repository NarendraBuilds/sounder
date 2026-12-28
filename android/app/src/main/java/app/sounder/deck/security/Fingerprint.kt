package app.sounder.deck.security

import java.security.MessageDigest

/**
 * Certificate fingerprints: `SHA-256(leaf certificate DER)` as 64 lowercase hex characters, no separators
 * (the value carried in the pairing QR and pinned by the client).
 */
object Fingerprint {
    /** Number of hex characters in a SHA-256 fingerprint. */
    const val HEX_LENGTH: Int = 64

    /** Number of leading hex characters the desktop shows as `fingerprint_short`. */
    const val SHORT_LENGTH: Int = 8

    /** SHA-256 of [der] as lowercase hex. */
    fun sha256Hex(der: ByteArray): String = toHex(MessageDigest.getInstance("SHA-256").digest(der))

    /** Lowercase hex encoding. */
    fun toHex(bytes: ByteArray): String = buildString(bytes.size * 2) {
        for (b in bytes) {
            val v = b.toInt() and 0xFF
            append(HEX[v shr 4]).append(HEX[v and 0xF])
        }
    }

    /**
     * Canonical form of a user- or QR-supplied fingerprint: separators (`:`, space, `-`) removed, lowercased.
     * Returns null unless the result is exactly [HEX_LENGTH] hex characters.
     */
    fun normalize(input: String): String? {
        val sb = StringBuilder(HEX_LENGTH)
        for (ch in input) {
            when {
                ch == ':' || ch == ' ' || ch == '-' -> continue
                ch in '0'..'9' || ch in 'a'..'f' -> sb.append(ch)
                ch in 'A'..'F' -> sb.append(ch.lowercaseChar())
                else -> return null
            }
        }
        return sb.toString().takeIf { it.length == HEX_LENGTH }
    }

    /** Constant-time comparison of two fingerprints after [normalize]; false if either is invalid. */
    fun matches(a: String, b: String): Boolean {
        val na = normalize(a) ?: return false
        val nb = normalize(b) ?: return false
        return MessageDigest.isEqual(na.toByteArray(Charsets.US_ASCII), nb.toByteArray(Charsets.US_ASCII))
    }

    /**
     * Human-friendly grouping for visual comparison, e.g. `AB12 CD34 …` (uppercase, groups of [groupSize]).
     * Invalid input is grouped as-is after stripping separators.
     */
    fun grouped(fp: String, groupSize: Int = 4, separator: String = " "): String {
        val clean = normalize(fp) ?: fp.filter { it.isLetterOrDigit() }.lowercase()
        if (groupSize <= 0) return clean.uppercase()
        return clean.uppercase().chunked(groupSize).joinToString(separator)
    }

    /** The first [SHORT_LENGTH] hex chars, grouped (matches the desktop's `fingerprint_short`). */
    fun short(fp: String): String = grouped((normalize(fp) ?: fp).take(SHORT_LENGTH))

    /**
     * Full fingerprint split into display lines of [groupsPerLine] groups, e.g. 4 lines of 4×4 chars.
     */
    fun displayLines(fp: String, groupsPerLine: Int = 4): List<String> =
        grouped(fp).split(' ').chunked(groupsPerLine.coerceAtLeast(1)).map { it.joinToString(" ") }

    /** True if [shortFp] (as shown on the desktop, any grouping/case) is a prefix of the full fingerprint [fp]. */
    fun matchesShort(fp: String, shortFp: String): Boolean {
        val full = normalize(fp) ?: return false
        val s = shortFp.filter { it.isLetterOrDigit() }.lowercase()
        return s.length >= SHORT_LENGTH && full.startsWith(s)
    }

    private const val HEX = "0123456789abcdef"
}
