package app.sounder.deck.protocol

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// Kotlin mirror of the shared deck types in `crates/sounder-model/src/deck.rs` (and the types it references).
// JSON field names and shapes match the Rust serde output exactly (see the TypeScript files in
// desktop/src/bindings).
//
// Conventions:
//  * Rust `Option<T>` -> nullable with a `null` default (the server sends explicit `null`s).
//  * Rust `u32`/`u64`/`i64` -> Long; `i32` and the protocol version -> Int; `f32` -> Float.
//  * Facet keys are plain strings (see Facet) so a newer server with extra facets never breaks decoding.
//  * Enum-typed properties carry a default so that an unknown enum value from a newer server is coerced
//    to the default instead of failing the whole frame (`coerceInputValues`).

/** Protocol version spoken by this client (`proto` in hello/pair). */
const val PROTOCOL_VERSION: Int = 1

/** Target of a `setVolume` command. Mirrors `VolumeTarget`. */
@Serializable
enum class VolumeTarget {
    @SerialName("soundboard") Soundboard,
    @SerialName("voice") Voice,
    @SerialName("monitor") Monitor,
}

/** What pressing a tile again does while its clip plays (PRD FR-3.3). Mirrors `PlaybackMode`. */
@Serializable
enum class PlaybackMode {
    @SerialName("playRestart") PlayRestart,
    @SerialName("playStop") PlayStop,
    @SerialName("holdToPlay") HoldToPlay,
    @SerialName("loop") Loop,
}

/** Mirrors `PlaybackState`. */
@Serializable
enum class PlaybackState {
    @SerialName("queued") Queued,
    @SerialName("playing") Playing,
    @SerialName("stopped") Stopped,
}

/** Mirrors `ContentRating`. */
@Serializable
enum class ContentRating {
    @SerialName("clean") Clean,
    @SerialName("mild") Mild,
    @SerialName("explicit") Explicit,
}

/** Mirrors `DeckPageKind`. */
@Serializable
enum class DeckPageKind {
    @SerialName("favorites") Favorites,
    @SerialName("collection") Collection,
    @SerialName("agent") Agent,
    @SerialName("recent") Recent,
}

/** Mirrors `ErrorCode`. */
@Serializable
enum class ErrorCode {
    @SerialName("unauthorized") Unauthorized,
    @SerialName("invalidPairingCode") InvalidPairingCode,
    @SerialName("pairingExpired") PairingExpired,
    @SerialName("protocolMismatch") ProtocolMismatch,
    @SerialName("unknownClip") UnknownClip,
    @SerialName("badRequest") BadRequest,
    @SerialName("rateLimited") RateLimited,
    @SerialName("internal") Internal,
}

/** Mirrors `SortOrder` (used by the optional server-side `query`). */
@Serializable
enum class SortOrder {
    @SerialName("relevance") Relevance,
    @SerialName("name") Name,
    @SerialName("recentlyAdded") RecentlyAdded,
    @SerialName("recentlyPlayed") RecentlyPlayed,
    @SerialName("mostPlayed") MostPlayed,
    @SerialName("duration") Duration,
    @SerialName("favoriteOrder") FavoriteOrder,
}

/** Clip as seen by the deck (no file paths, no provenance). Mirrors `DeckClip`. */
@Serializable
data class DeckClip(
    val id: String,
    val name: String,
    val emoji: String = "",
    val color: String = "",
    val durationMs: Long = 0,
    val isFavorite: Boolean = false,
    val favoriteOrder: Int? = null,
    val playbackMode: PlaybackMode = PlaybackMode.PlayRestart,
    /** Display label of the first hotkey bound to this clip, e.g. "Ctrl+Alt+1". */
    val hotkey: String? = null,
    val contentRating: ContentRating = ContentRating.Clean,
    val misleading: Boolean = false,
    /** Stored + derived facet values keyed by facet key (see [Facet]), so the phone can filter offline. */
    val facets: Map<String, List<String>> = emptyMap(),
)

/** One swipeable deck page. Mirrors `DeckPage`. */
@Serializable
data class DeckPage(
    val id: String,
    val title: String,
    val emoji: String = "",
    val kind: DeckPageKind = DeckPageKind.Collection,
    val clipIds: List<String> = emptyList(),
)

/** A voice preset the deck can switch to. Mirrors `DeckPreset`. */
@Serializable
data class DeckPreset(
    val id: String,
    val name: String,
    val emoji: String = "",
)

/** Live desktop state. Mirrors `DeckState` (sent flattened inside the `state` event). */
@Serializable
data class DeckState(
    val fxEnabled: Boolean,
    val presetId: String,
    val micMuted: Boolean,
    val gateOpen: Boolean,
    val soundboardDb: Float,
    val voiceDb: Float,
    val monitorDb: Float,
    val activeProfileId: String? = null,
    val activeProfileName: String? = null,
)

/** Describes one facet for filter UIs. Mirrors `FacetDef`. */
@Serializable
data class FacetDef(
    /** Facet key, e.g. `memeType` (see [Facet]). */
    val facet: String,
    val label: String,
    val derived: Boolean = false,
    /** Whether a clip may carry several values of this facet. */
    val multi: Boolean = false,
    /** Only show this facet when the `category` filter includes one of these values (empty = always). */
    val shownForCategories: List<String> = emptyList(),
    val values: List<FacetValue> = emptyList(),
)

/** One value of a facet. Mirrors `FacetValue`. */
@Serializable
data class FacetValue(
    val id: String,
    val label: String,
    val emoji: String? = null,
    val description: String? = null,
    /** Hidden from filter UIs unless the matching visibility setting is on (ear-rape, explicit). */
    val hiddenByDefault: Boolean = false,
)

/** Visibility overrides for a server-side query. Mirrors `Visibility`. */
@Serializable
data class Visibility(
    val showExplicit: Boolean = false,
    val showEarRape: Boolean = false,
    /** Hide `misleading` clips (on for competitive game profiles). */
    val hideMisleading: Boolean = false,
)

/**
 * Library query for the optional server-side `query` op. Mirrors `ClipQuery`
 * (facets are ANDed with each other; values within one facet are ORed).
 */
@Serializable
data class ClipQuery(
    val text: String? = null,
    val facets: Map<String, List<String>> = emptyMap(),
    /** Restrict to the members of a collection (manual or smart). */
    val collectionId: String? = null,
    val sort: SortOrder = SortOrder.Relevance,
    val limit: Long? = null,
    val offset: Long? = null,
    /** Visibility overrides; `null` = use the user's settings + active profile. */
    val visibility: Visibility? = null,
)

/** Contents of the pairing QR code / deep link. Mirrors `PairingPayload` (see [app.sounder.deck.pairing.PairingUri]). */
data class PairingPayload(
    val version: Int,
    val hosts: List<String>,
    val port: Int,
    val code: String,
    /** SHA-256 of the server's DER certificate, lowercase hex, no separators. The client pins it. */
    val certSha256: String,
    val serverId: String,
    val serverName: String,
)

/** WebSocket close codes used by the server (mirrors `deck::close_code`). */
object CloseCodes {
    /** Normal closure (used by the client when it disconnects on purpose). */
    const val NORMAL: Int = 1000

    /** Server shutting down: reconnect with backoff. */
    const val GOING_AWAY: Int = 1001

    /** Server outbound queue overflow (policy violation): reconnect. */
    const val POLICY_VIOLATION: Int = 1008

    /** Not authenticated in time / bad credentials: offer re-pairing, do not loop. */
    const val UNAUTHORIZED: Int = 4401

    /** Device revoked on the desktop: forget the credentials. */
    const val REVOKED: Int = 4403

    /** Protocol mismatch: ask the user to update the app. */
    const val PROTOCOL_MISMATCH: Int = 4426
}

/** Default deck server port. */
const val DEFAULT_PORT: Int = 47820
