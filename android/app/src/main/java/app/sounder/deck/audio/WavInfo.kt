package app.sounder.deck.audio

import java.util.Base64

/** Parsed header of a PCM WAV file (preview audio is mono 16-bit, 24 kHz, at most 8 s). */
data class WavInfo(
    val channels: Int,
    val sampleRate: Int,
    val bitsPerSample: Int,
    /** Bytes of PCM payload actually present. */
    val dataBytes: Int,
) {
    /** Playback length in milliseconds. */
    val durationMs: Long
        get() {
            val bytesPerSecond = sampleRate.toLong() * channels * (bitsPerSample / 8)
            return if (bytesPerSecond <= 0) 0 else dataBytes * 1000L / bytesPerSecond
        }

    /** Validation and decoding of preview payloads. */
    companion object {
        /** Upper bound for decoded previews (the protocol caps `previewData` frames at ~600 KiB). */
        const val MAX_PREVIEW_BYTES: Int = 1 shl 20

        /** Decode `previewData.dataB64`; null if it is not valid base64 or too large. */
        fun decodeBase64(dataB64: String): ByteArray? {
            if (dataB64.length > MAX_PREVIEW_BYTES / 3 * 4 + 4) return null
            return try {
                Base64.getMimeDecoder().decode(dataB64)
            } catch (_: IllegalArgumentException) {
                null
            }
        }

        /**
         * Parse a RIFF/WAVE header with a PCM (format 1) `fmt ` chunk and a `data` chunk. Unknown chunks are
         * skipped; a `data` chunk that claims more bytes than present is clamped. Null if not a playable WAV.
         */
        fun parse(bytes: ByteArray): WavInfo? {
            if (bytes.size < 12 || !bytes.ascii(0, "RIFF") || !bytes.ascii(8, "WAVE")) return null
            var pos = 12
            var channels = 0
            var rate = 0
            var bits = 0
            var format = 0
            while (pos + 8 <= bytes.size) {
                val id = String(bytes, pos, 4, Charsets.US_ASCII)
                val size = bytes.u32le(pos + 4)
                val body = pos + 8
                if (size < 0) return null
                when (id) {
                    "fmt " -> {
                        if (size < 16 || body + 16 > bytes.size) return null
                        format = bytes.u16le(body)
                        channels = bytes.u16le(body + 2)
                        rate = bytes.u32le(body + 4).toInt()
                        bits = bytes.u16le(body + 14)
                    }
                    "data" -> {
                        if (format != PCM && format != EXTENSIBLE) return null
                        if (channels !in 1..8 || rate !in 1..384_000 || bits !in setOf(8, 16, 24, 32)) return null
                        val present = (bytes.size - body).coerceAtLeast(0)
                        val data = minOf(size, present.toLong()).toInt()
                        return WavInfo(channels, rate, bits, data)
                    }
                }
                val next = body.toLong() + size + (size and 1L) // chunks are word aligned
                if (next > Int.MAX_VALUE) return null
                pos = next.toInt()
            }
            return null
        }

        private const val PCM = 1
        private const val EXTENSIBLE = 0xFFFE

        private fun ByteArray.ascii(at: Int, s: String): Boolean =
            at + s.length <= size && s.indices.all { this[at + it] == s[it].code.toByte() }

        private fun ByteArray.u16le(at: Int): Int = (this[at].toInt() and 0xFF) or ((this[at + 1].toInt() and 0xFF) shl 8)

        private fun ByteArray.u32le(at: Int): Long =
            (u16le(at).toLong()) or (u16le(at + 2).toLong() shl 16)
    }
}
