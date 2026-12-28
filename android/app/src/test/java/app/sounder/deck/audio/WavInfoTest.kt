package app.sounder.deck.audio

import java.io.ByteArrayOutputStream
import java.util.Base64
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class WavInfoTest {

    private class Riff {
        private val out = ByteArrayOutputStream()

        fun u16(v: Int) = apply {
            out.write(v and 0xFF)
            out.write((v shr 8) and 0xFF)
        }

        fun u32(v: Long) = apply {
            u16((v and 0xFFFF).toInt())
            u16(((v shr 16) and 0xFFFF).toInt())
        }

        fun ascii(s: String) = apply { out.write(s.toByteArray(Charsets.US_ASCII)) }

        fun bytes(n: Int) = apply { out.write(ByteArray(n)) }

        fun fmt(format: Int = 1, channels: Int = 1, rate: Int = 24_000, bits: Int = 16) = apply {
            ascii("fmt ").u32(16)
            u16(format).u16(channels).u32(rate.toLong())
            u32(rate.toLong() * channels * bits / 8).u16(channels * bits / 8).u16(bits)
        }

        fun data(claimed: Long, present: Int = claimed.toInt()) = apply { ascii("data").u32(claimed).bytes(present) }

        fun chunk(id: String, size: Int) = apply { ascii(id).u32(size.toLong()).bytes(size + (size and 1)) }

        fun build(): ByteArray {
            val body = out.toByteArray()
            return Riff().ascii("RIFF").u32(body.size + 4L).ascii("WAVE").out.toByteArray() + body
        }
    }

    @Test
    fun `parses a mono 16-bit preview`() {
        val info = WavInfo.parse(Riff().fmt().data(48_000).build())
        assertEquals(WavInfo(channels = 1, sampleRate = 24_000, bitsPerSample = 16, dataBytes = 48_000), info)
        assertEquals(1_000L, info!!.durationMs)
    }

    @Test
    fun `unknown and odd-sized chunks are skipped`() {
        val wav = Riff().chunk("LIST", 5).fmt(channels = 2, rate = 48_000).chunk("fact", 4).data(19_200).build()
        val info = WavInfo.parse(wav)!!
        assertEquals(2, info.channels)
        assertEquals(48_000, info.sampleRate)
        assertEquals(100L, info.durationMs)
    }

    @Test
    fun `a data chunk longer than the file is clamped`() {
        val info = WavInfo.parse(Riff().fmt().data(claimed = 0xFFFF_FFFFL, present = 4_800).build())!!
        assertEquals(4_800, info.dataBytes)
        assertEquals(100L, info.durationMs)
    }

    @Test
    fun `extensible format is accepted`() {
        val info = WavInfo.parse(Riff().fmt(format = 0xFFFE, bits = 24).data(72).build())
        assertEquals(24, info?.bitsPerSample)
    }

    @Test
    fun `non playable files are rejected`() {
        assertNull(WavInfo.parse(ByteArray(0)))
        assertNull(WavInfo.parse("RIFF....WAV".toByteArray()))
        assertNull("not RIFF", WavInfo.parse("RIFX\u0000\u0000\u0000\u0000WAVE".toByteArray()))
        assertNull("not WAVE", WavInfo.parse("RIFF\u0000\u0000\u0000\u0000AVI ".toByteArray()))
        assertNull("no data chunk", WavInfo.parse(Riff().fmt().build()))
        assertNull("data before fmt", WavInfo.parse(Riff().data(10).fmt().build()))
        assertNull("float format", WavInfo.parse(Riff().fmt(format = 3, bits = 32).data(8).build()))
        assertNull("odd bit depth", WavInfo.parse(Riff().fmt(bits = 12).data(8).build()))
        assertNull("no channels", WavInfo.parse(Riff().fmt(channels = 0).data(8).build()))
        assertNull("zero rate", WavInfo.parse(Riff().fmt(rate = 0).data(8).build()))
        assertNull("truncated fmt", WavInfo.parse(Riff().ascii("fmt ").u32(16).u16(1).build()))
        assertNull("short fmt", WavInfo.parse(Riff().ascii("fmt ").u32(8).bytes(8).data(8).build()))
    }

    @Test
    fun `duration of a degenerate header is zero`() {
        assertEquals(0L, WavInfo(channels = 1, sampleRate = 0, bitsPerSample = 16, dataBytes = 100).durationMs)
        assertEquals(0L, WavInfo(channels = 1, sampleRate = 8_000, bitsPerSample = 4, dataBytes = 100).durationMs)
    }

    @Test
    fun `base64 previews are decoded with size limits`() {
        val wav = Riff().fmt().data(16).build()
        val b64 = Base64.getEncoder().encodeToString(wav)
        assertArrayEquals(wav, WavInfo.decodeBase64(b64))
        assertArrayEquals("MIME line breaks are tolerated", wav, WavInfo.decodeBase64(b64.chunked(20).joinToString("\r\n")))
        assertNull("broken padding", WavInfo.decodeBase64("QQ=A"))
        assertNull("too large", WavInfo.decodeBase64("A".repeat(WavInfo.MAX_PREVIEW_BYTES / 3 * 4 + 8)))
    }
}
