package app.sounder.deck.audio

import android.content.Context
import android.media.AudioAttributes
import android.media.MediaPlayer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException

/** Result of [PreviewPlayback.play]. */
enum class PreviewResult { Playing, InvalidAudio, Failed }

/** Phone-side preview playback (an interface so the view model can be tested without MediaPlayer). */
interface PreviewPlayback {
    /** Clip whose preview is currently playing. */
    val playingClipId: StateFlow<String?>

    /** Decode, validate and play [dataB64] (base64 WAV) for [clipId], replacing any current preview. */
    suspend fun play(clipId: String, dataB64: String): PreviewResult

    /** Stop the current preview, if any. */
    fun stop()
}

/**
 * Plays `previewData` audio on the phone ("Preview on phone", PROTOCOL.md §4). The WAV is validated, written
 * to the app cache and played with [MediaPlayer]; only one preview plays at a time. Main-thread API.
 */
class PreviewPlayer(context: Context) : PreviewPlayback {
    private val cacheDir = context.applicationContext.cacheDir
    private var player: MediaPlayer? = null
    private val _playingClipId = MutableStateFlow<String?>(null)

    override val playingClipId: StateFlow<String?> = _playingClipId.asStateFlow()

    override suspend fun play(clipId: String, dataB64: String): PreviewResult {
        stop() // release the old player before its file is overwritten
        val file = withContext(Dispatchers.IO) {
            val bytes = WavInfo.decodeBase64(dataB64) ?: return@withContext null
            WavInfo.parse(bytes) ?: return@withContext null
            try {
                File(cacheDir, PREVIEW_FILE).also { it.writeBytes(bytes) }
            } catch (_: IOException) {
                null
            }
        } ?: return PreviewResult.InvalidAudio
        stop()
        val mp = MediaPlayer()
        return try {
            mp.setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                    .build(),
            )
            mp.setDataSource(file.absolutePath)
            mp.setOnCompletionListener { finished(it) }
            mp.setOnErrorListener { p, _, _ ->
                finished(p)
                true
            }
            mp.prepare() // a local file of at most a few hundred KiB
            mp.start()
            player = mp
            _playingClipId.value = clipId
            PreviewResult.Playing
        } catch (_: IOException) {
            mp.release()
            PreviewResult.Failed
        } catch (_: IllegalStateException) {
            mp.release()
            PreviewResult.Failed
        } catch (_: IllegalArgumentException) {
            mp.release()
            PreviewResult.Failed
        } catch (_: SecurityException) {
            mp.release()
            PreviewResult.Failed
        }
    }

    override fun stop() {
        val mp = player ?: return
        player = null
        _playingClipId.value = null
        try {
            mp.stop()
        } catch (_: IllegalStateException) {
        }
        mp.release()
    }

    private fun finished(mp: MediaPlayer) {
        if (player === mp) {
            player = null
            _playingClipId.value = null
        }
        mp.release()
    }

    private companion object {
        const val PREVIEW_FILE = "preview.wav"
    }
}
