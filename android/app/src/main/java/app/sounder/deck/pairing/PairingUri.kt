package app.sounder.deck.pairing

import app.sounder.deck.protocol.PairingPayload
import app.sounder.deck.security.Fingerprint
import java.io.ByteArrayOutputStream

/** Why a pairing URI could not be parsed. */
enum class PairingUriError {
    /** Not a `sounder://pair?…` URI. */
    NotPairingUri,

    /** `v` is missing, not a number, or a version this app does not support. */
    UnsupportedVersion,

    /** `h` is missing or contains no usable host. */
    MissingHosts,

    /** `p` is missing or not a TCP port. */
    BadPort,

    /** `c` is not an 8-character pairing code. */
    BadCode,

    /** `fp` is not a 64-hex-character SHA-256. */
    BadFingerprint,

    /** Malformed percent-encoding. */
    BadEncoding,
}

/** Outcome of [PairingUri.parse]. */
sealed interface PairingUriResult {
    /** Parsed successfully. */
    data class Ok(val payload: PairingPayload) : PairingUriResult

    /** Rejected input. */
    data class Invalid(val error: PairingUriError) : PairingUriResult
}

/**
 * Parser/formatter for `sounder://pair?v=1&h=<ip>[,<ip>…]&p=<port>&c=<code>&fp=<sha256-hex>&id=<server-id>&n=<name>`.
 *
 * Mirrors `PairingPayload::to_uri` in Rust: every value is percent-encoded (RFC 3986 unreserved set kept),
 * and hosts are percent-encoded individually and joined with a literal `,`. Pure Kotlin, so it is JVM-testable.
 */
object PairingUri {
    /** URI scheme. */
    const val SCHEME: String = "sounder"

    /** Highest pairing payload version this app understands. */
    const val MAX_VERSION: Int = 1

    /** Parse a scanned or deep-linked pairing URI. Never throws. */
    fun parse(raw: String): PairingUriResult {
        val text = raw.trim()
        val prefixEnd = matchPrefix(text) ?: return invalid(PairingUriError.NotPairingUri)
        val query = text.substring(prefixEnd).substringBefore('#')
        val params = HashMap<String, String>()
        for (part in query.split('&')) {
            if (part.isEmpty()) continue
            val eq = part.indexOf('=')
            val key = if (eq < 0) part else part.substring(0, eq)
            val value = if (eq < 0) "" else part.substring(eq + 1)
            // First occurrence wins; duplicates are ignored.
            params.putIfAbsent(key, value)
        }

        val version = params["v"]?.toIntOrNull()
        if (version == null || version < 1 || version > MAX_VERSION) return invalid(PairingUriError.UnsupportedVersion)

        val rawHosts = params["h"] ?: return invalid(PairingUriError.MissingHosts)
        val hosts = ArrayList<String>()
        for (h in rawHosts.split(',')) {
            val decoded = percentDecode(h) ?: return invalid(PairingUriError.BadEncoding)
            val host = decoded.trim().removePrefix("[").removeSuffix("]")
            if (host.isNotEmpty() && host !in hosts && isPlausibleHost(host)) hosts += host
        }
        if (hosts.isEmpty()) return invalid(PairingUriError.MissingHosts)

        val port = params["p"]?.toIntOrNull()
        if (port == null || port !in 1..65535) return invalid(PairingUriError.BadPort)

        val rawCode = params["c"]?.let { percentDecode(it) ?: return invalid(PairingUriError.BadEncoding) }
        val code = rawCode?.let { PairingCode.normalize(it) } ?: return invalid(PairingUriError.BadCode)

        val fp = params["fp"]?.let { Fingerprint.normalize(it) } ?: return invalid(PairingUriError.BadFingerprint)

        val serverId = params["id"]?.let { percentDecode(it) ?: return invalid(PairingUriError.BadEncoding) } ?: ""
        val name = params["n"]?.let { percentDecode(it) ?: return invalid(PairingUriError.BadEncoding) }
            ?.trim().orEmpty()

        return PairingUriResult.Ok(
            PairingPayload(
                version = version,
                hosts = hosts,
                port = port,
                code = code,
                certSha256 = fp,
                serverId = serverId,
                serverName = name.ifEmpty { hosts.first() },
            ),
        )
    }

    /** Format a payload exactly like Rust `PairingPayload::to_uri`. */
    fun format(p: PairingPayload): String = buildString {
        append("sounder://pair?v=").append(p.version)
        append("&h=").append(p.hosts.joinToString(",") { percentEncode(it) })
        append("&p=").append(p.port)
        append("&c=").append(percentEncode(p.code))
        append("&fp=").append(p.certSha256)
        append("&id=").append(percentEncode(p.serverId))
        append("&n=").append(percentEncode(p.serverName))
    }

    /** True if [raw] looks like a pairing URI (cheap pre-check for the QR scanner). */
    fun looksLikePairingUri(raw: String): Boolean = matchPrefix(raw.trim()) != null

    /** Returns the index just past `sounder://pair?` (case-insensitive scheme and host), or null. */
    private fun matchPrefix(text: String): Int? {
        val schemeEnd = text.indexOf("://")
        if (schemeEnd <= 0 || !text.substring(0, schemeEnd).equals(SCHEME, ignoreCase = true)) return null
        val rest = text.substring(schemeEnd + 3)
        val q = rest.indexOf('?')
        if (q < 0) return null
        val authorityAndPath = rest.substring(0, q).trimEnd('/')
        if (!authorityAndPath.equals("pair", ignoreCase = true)) return null
        return schemeEnd + 3 + q + 1
    }

    /** Cheap sanity check for a host name or IP literal (no whitespace, URL delimiters or userinfo). */
    fun isPlausibleHost(host: String): Boolean =
        host.isNotEmpty() && host.length <= 253 &&
            host.none { it.isWhitespace() || it == '/' || it == '?' || it == '#' || it == '@' || it == '[' || it == ']' }

    private fun invalid(e: PairingUriError) = PairingUriResult.Invalid(e)

    /** RFC 3986 percent-encoding keeping only unreserved characters (same as the Rust encoder). */
    fun percentEncode(s: String): String = buildString {
        for (b in s.toByteArray(Charsets.UTF_8)) {
            val c = b.toInt() and 0xFF
            val ch = c.toChar()
            if (ch in 'A'..'Z' || ch in 'a'..'z' || ch in '0'..'9' || ch == '-' || ch == '_' || ch == '.' || ch == '~') {
                append(ch)
            } else {
                append('%').append(HEX[c shr 4]).append(HEX[c and 0xF])
            }
        }
    }

    /**
     * Percent-decode as UTF-8; `+` is treated as a space (the Rust encoder always escapes a literal `+`).
     * Returns null on a truncated or non-hex escape.
     */
    fun percentDecode(s: String): String? {
        if ('%' !in s && '+' !in s) return s
        val out = ByteArrayOutputStream(s.length)
        var i = 0
        while (i < s.length) {
            val ch = s[i]
            when {
                ch == '%' -> {
                    if (i + 2 >= s.length) return null
                    val hi = Character.digit(s[i + 1], 16)
                    val lo = Character.digit(s[i + 2], 16)
                    if (hi < 0 || lo < 0) return null
                    out.write((hi shl 4) or lo)
                    i += 3
                }
                ch == '+' -> {
                    out.write(' '.code)
                    i++
                }
                else -> {
                    // Keep surrogate pairs together so the code point survives UTF-8 re-encoding.
                    val len = if (Character.isHighSurrogate(ch) && i + 1 < s.length) 2 else 1
                    out.write(s.substring(i, i + len).toByteArray(Charsets.UTF_8))
                    i += len
                }
            }
        }
        return out.toString(Charsets.UTF_8.name())
    }

    private const val HEX = "0123456789ABCDEF"
}
