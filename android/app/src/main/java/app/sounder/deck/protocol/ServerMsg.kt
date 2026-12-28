package app.sounder.deck.protocol

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonClassDiscriminator

/**
 * Server -> client events, tagged by `"ev"`. Mirrors Rust `deck::ServerMsg`.
 * Property order matches the Rust declaration so encoded JSON is byte-identical to serde's output.
 */
@Serializable
@JsonClassDiscriminator("ev")
sealed class ServerMsg {
    /** Sent after a successful `hello`; followed by `librarySnapshot` and `state`. */
    @Serializable
    @SerialName("welcome")
    data class Welcome(
        val serverId: String,
        val serverName: String,
        val proto: Int,
        val appVersion: String,
        val deviceId: String,
    ) : ServerMsg()

    /** Sent after a successful `pair`; persist [deviceId] + [token]. The server then continues as after `hello`. */
    @Serializable
    @SerialName("paired")
    data class Paired(
        val deviceId: String,
        val token: String,
        val serverId: String,
        val serverName: String,
    ) : ServerMsg()

    /** A request failed. */
    @Serializable
    @SerialName("error")
    data class Error(
        val code: ErrorCode = ErrorCode.Internal,
        val message: String = "",
        val requestId: String? = null,
    ) : ServerMsg()

    /** Answer to [ClientMsg.Ping]; [ts] echoes the client timestamp. */
    @Serializable
    @SerialName("pong")
    data class Pong(val ts: Long, val serverTs: Long) : ServerMsg()

    /** Full library state; replaces everything the client holds. */
    @Serializable
    @SerialName("librarySnapshot")
    data class LibrarySnapshot(
        val version: Long,
        val clips: List<DeckClip> = emptyList(),
        val pages: List<DeckPage> = emptyList(),
        val presets: List<DeckPreset> = emptyList(),
        val taxonomy: List<FacetDef> = emptyList(),
    ) : ServerMsg()

    /** Incremental change; apply only if [baseVersion] equals the client's version, else `requestSnapshot`. */
    @Serializable
    @SerialName("libraryDelta")
    data class LibraryDelta(
        val baseVersion: Long,
        val version: Long,
        val upserts: List<DeckClip> = emptyList(),
        val deletes: List<String> = emptyList(),
        /** Full replacement page list when pages changed. */
        val pages: List<DeckPage>? = null,
    ) : ServerMsg()

    /** Playback progress of one clip (broadcast to all decks). */
    @Serializable
    @SerialName("playback")
    data class Playback(
        val clipId: String,
        val state: PlaybackState = PlaybackState.Stopped,
        val posMs: Long = 0,
        val durMs: Long = 0,
    ) : ServerMsg()

    /**
     * Desktop state. On the wire the [DeckState] fields are flattened next to the tag:
     * `{"ev":"state","fxEnabled":…,"presetId":…,…}` (Rust newtype variant `State(DeckState)`).
     */
    @Serializable
    @SerialName("state")
    data class State(
        val fxEnabled: Boolean,
        val presetId: String,
        val micMuted: Boolean,
        val gateOpen: Boolean,
        val soundboardDb: Float,
        val voiceDb: Float,
        val monitorDb: Float,
        val activeProfileId: String? = null,
        val activeProfileName: String? = null,
    ) : ServerMsg() {
        /** The un-flattened [DeckState]. */
        fun toDeckState(): DeckState = DeckState(
            fxEnabled = fxEnabled,
            presetId = presetId,
            micMuted = micMuted,
            gateOpen = gateOpen,
            soundboardDb = soundboardDb,
            voiceDb = voiceDb,
            monitorDb = monitorDb,
            activeProfileId = activeProfileId,
            activeProfileName = activeProfileName,
        )

        companion object {
            /** Wrap a [DeckState] as a `state` event. */
            fun of(s: DeckState): State = State(
                fxEnabled = s.fxEnabled,
                presetId = s.presetId,
                micMuted = s.micMuted,
                gateOpen = s.gateOpen,
                soundboardDb = s.soundboardDb,
                voiceDb = s.voiceDb,
                monitorDb = s.monitorDb,
                activeProfileId = s.activeProfileId,
                activeProfileName = s.activeProfileName,
            )
        }
    }

    /** Answer to [ClientMsg.Query]. */
    @Serializable
    @SerialName("queryResult")
    data class QueryResult(
        val requestId: String,
        val clipIds: List<String> = emptyList(),
        val total: Long = 0,
    ) : ServerMsg()

    /** Answer to [ClientMsg.Preview]: [dataB64] is a mono 16-bit PCM WAV (24 kHz), at most ~8 s. */
    @Serializable
    @SerialName("previewData")
    data class PreviewData(
        val requestId: String,
        val clipId: String,
        val mime: String = "audio/wav",
        val dataB64: String,
    ) : ServerMsg()

    /** A play request was refused by the spam guard. */
    @Serializable
    @SerialName("rateLimited")
    data class RateLimited(val clipId: String, val retryAfterMs: Long = 0) : ServerMsg()

    /** A desktop macro asked decks to show a page. */
    @Serializable
    @SerialName("showPage")
    data class ShowPage(val pageId: String) : ServerMsg()

    /** The desktop revoked this device; forget its credentials. The server then closes with 4403. */
    @Serializable
    @SerialName("revoked")
    data object Revoked : ServerMsg()
}
