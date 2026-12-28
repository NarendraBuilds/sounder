package app.sounder.deck.pairing

import app.sounder.deck.protocol.DEFAULT_PORT

/** Validation of the manual pairing form (host[s], port, 8-character code). */
object ManualEntry {
    /** What is wrong with the form. */
    enum class Problem { NoHost, BadHost, BadPort, BadCode }

    /** Validated form. */
    data class Valid(val hosts: List<String>, val port: Int, val code: String)

    /** Result of [validate]. */
    sealed interface Result {
        /** The form is usable. */
        data class Ok(val entry: Valid) : Result

        /** One or more fields are invalid. */
        data class Invalid(val problems: Set<Problem>) : Result
    }

    /**
     * Validate the form. [hostsText] may hold several hosts separated by commas/spaces; a single `host:port`
     * (or `[v6]:port`) sets the port when [portText] is blank. A blank port means [DEFAULT_PORT].
     */
    fun validate(hostsText: String, portText: String, codeText: String): Result {
        val problems = mutableSetOf<Problem>()
        var portFromHost: Int? = null
        val hosts = mutableListOf<String>()
        val parts = hostsText.split(',', ' ', '\n', '\t').map { it.trim() }.filter { it.isNotEmpty() }
        if (parts.isEmpty()) problems += Problem.NoHost
        for (part in parts) {
            val (host, port) = splitHostPort(part) ?: run {
                problems += Problem.BadHost
                null to null
            }
            if (host == null) continue
            if (!PairingUri.isPlausibleHost(host)) {
                problems += Problem.BadHost
                continue
            }
            if (port != null) portFromHost = port
            if (host !in hosts) hosts += host
        }
        val port = when {
            portText.isNotBlank() -> portText.trim().toIntOrNull()?.takeIf { it in 1..65535 }
            portFromHost != null -> portFromHost
            else -> DEFAULT_PORT
        }
        if (port == null) problems += Problem.BadPort
        val code = PairingCode.normalize(codeText)
        if (code == null) problems += Problem.BadCode
        return if (problems.isEmpty() && port != null && code != null) {
            Result.Ok(Valid(hosts, port, code))
        } else {
            Result.Invalid(problems)
        }
    }

    /** `host`, `host:port`, `[v6]`, `[v6]:port` or a bare IPv6 literal; null if a given port is invalid. */
    fun splitHostPort(s: String): Pair<String, Int?>? {
        if (s.startsWith("[")) {
            val end = s.indexOf(']')
            if (end < 0) return null
            val host = s.substring(1, end)
            val rest = s.substring(end + 1)
            if (rest.isEmpty()) return host to null
            if (!rest.startsWith(":")) return null
            val port = rest.substring(1).toIntOrNull()?.takeIf { it in 1..65535 } ?: return null
            return host to port
        }
        val colons = s.count { it == ':' }
        if (colons == 1) {
            val host = s.substringBefore(':')
            val port = s.substringAfter(':').toIntOrNull()?.takeIf { it in 1..65535 } ?: return null
            return host to port
        }
        return s to null // plain host, or a bare IPv6 literal
    }
}
