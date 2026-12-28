package app.sounder.deck.protocol

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonClassDiscriminator

/**
 * Client -> server messages, tagged by `"op"`. Mirrors Rust `deck::ClientMsg`.
 * Property order matches the Rust declaration so encoded JSON is byte-identical to serde's output.
 */
@Serializable
@JsonClassDiscriminator("op")
sealed class ClientMsg {
    /** Authenticate a previously paired device. */
    @Serializable
    @SerialName("hello")
    data class Hello(
        val deviceId: String,
        val token: String,
        val proto: Int,
        val appVersion: String,
    ) : ClientMsg()

    /** Pair a new device using the one-time code from the desktop QR / pairing screen. */
    @Serializable
    @SerialName("pair")
    data class Pair(
        val pairingCode: String,
        val deviceName: String,
        val platform: String,
        val proto: Int,
        val appVersion: String,
    ) : ClientMsg()

    /** Latency probe (client clock, ms); answered with [ServerMsg.Pong]. */
    @Serializable
    @SerialName("ping")
    data class Ping(val ts: Long) : ClientMsg()

    /** Tile pressed. For hold-to-play clips the client must send [Release] on finger up. */
    @Serializable
    @SerialName("play")
    data class Play(val clipId: String) : ClientMsg()

    /** Finger lifted from a hold-to-play tile. */
    @Serializable
    @SerialName("release")
    data class Release(val clipId: String) : ClientMsg()

    /** Stop one clip. */
    @Serializable
    @SerialName("stop")
    data class Stop(val clipId: String) : ClientMsg()

    /** Stop every playing clip. */
    @Serializable
    @SerialName("stopAll")
    data object StopAll : ClientMsg()

    /** Stop everything and bypass FX (same as the desktop panic hotkey). */
    @Serializable
    @SerialName("panic")
    data object Panic : ClientMsg()

    /** Switch the active voice preset. */
    @Serializable
    @SerialName("setPreset")
    data class SetPreset(val presetId: String) : ClientMsg()

    /** Enable or bypass the voice FX chain. */
    @Serializable
    @SerialName("setFx")
    data class SetFx(val enabled: Boolean) : ClientMsg()

    /** Mute or unmute the microphone path. */
    @Serializable
    @SerialName("setMicMuted")
    data class SetMicMuted(val muted: Boolean) : ClientMsg()

    /** Set a bus volume in dB. */
    @Serializable
    @SerialName("setVolume")
    data class SetVolume(val target: VolumeTarget, val db: Float) : ClientMsg()

    /** Toggle a clip's favorite flag; causes a `libraryDelta`. */
    @Serializable
    @SerialName("toggleFavorite")
    data class ToggleFavorite(val clipId: String) : ClientMsg()

    /** New favorites order; causes a `libraryDelta` with `pages`. */
    @Serializable
    @SerialName("reorderFavorites")
    data class ReorderFavorites(val clipIds: List<String>) : ClientMsg()

    /** Server-side filter/search; answered with [ServerMsg.QueryResult]. */
    @Serializable
    @SerialName("query")
    data class Query(val requestId: String, val query: ClipQuery) : ClientMsg()

    /** Ask for a short preview to play on the phone; answered with [ServerMsg.PreviewData]. */
    @Serializable
    @SerialName("preview")
    data class Preview(val requestId: String, val clipId: String) : ClientMsg()

    /** Ask for a fresh [ServerMsg.LibrarySnapshot]. */
    @Serializable
    @SerialName("requestSnapshot")
    data object RequestSnapshot : ClientMsg()
}
