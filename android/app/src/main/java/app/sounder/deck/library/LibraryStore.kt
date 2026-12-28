package app.sounder.deck.library

import app.sounder.deck.protocol.DeckClip
import app.sounder.deck.protocol.DeckPage
import app.sounder.deck.protocol.DeckPageKind
import app.sounder.deck.protocol.DeckPreset
import app.sounder.deck.protocol.FacetDef
import app.sounder.deck.protocol.ServerMsg

/**
 * The deck's copy of the desktop library.
 *
 * @property version library version of the last applied snapshot/delta; null before the first snapshot.
 * @property clips visible clips by id, in server order (upserts of new clips are appended).
 * @property awaitingSnapshot a `requestSnapshot` is outstanding (so mismatched deltas don't re-request).
 */
data class LibraryState(
    val version: Long? = null,
    val clips: Map<String, DeckClip> = emptyMap(),
    val pages: List<DeckPage> = emptyList(),
    val presets: List<DeckPreset> = emptyList(),
    val taxonomy: List<FacetDef> = emptyList(),
    val awaitingSnapshot: Boolean = false,
) {
    /** True once a snapshot has been applied. */
    val hasSnapshot: Boolean get() = version != null

    /** The clips of [page] in page order; ids without a visible clip are skipped. */
    fun clipsOf(page: DeckPage): List<DeckClip> = page.clipIds.mapNotNull { clips[it] }

    /** The first favorites page, if the desktop sends one. */
    val favoritesPage: DeckPage? get() = pages.firstOrNull { it.kind == DeckPageKind.Favorites }

    /** Page by id. */
    fun page(id: String): DeckPage? = pages.firstOrNull { it.id == id }

    /** All clips sorted by name (for the local "Browse" page). */
    val allClipsByName: List<DeckClip> get() = clips.values.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.name })
}

/** Result of reducing one server message into the library. */
data class LibraryReduction(
    val state: LibraryState,
    /** The client must send `requestSnapshot` (delta did not apply to our version). */
    val requestSnapshot: Boolean = false,
)

/**
 * Pure reducer for library sync (docs/PROTOCOL.md §4 "Library sync"):
 *  * `librarySnapshot` replaces everything.
 *  * `libraryDelta` applies only when `baseVersion == version`; otherwise a snapshot is requested (once).
 *  * `pages`, when present in a delta, replaces the whole page list.
 */
object LibraryStore {
    /** Replace the whole library with [snapshot]. */
    fun applySnapshot(snapshot: ServerMsg.LibrarySnapshot): LibraryState {
        val clips = LinkedHashMap<String, DeckClip>(snapshot.clips.size * 2)
        for (c in snapshot.clips) clips[c.id] = c
        return LibraryState(
            version = snapshot.version,
            clips = clips,
            pages = snapshot.pages,
            presets = snapshot.presets,
            taxonomy = snapshot.taxonomy,
            awaitingSnapshot = false,
        )
    }

    /** Apply [delta] to [state] if versions line up; otherwise ask for a snapshot. */
    fun applyDelta(state: LibraryState, delta: ServerMsg.LibraryDelta): LibraryReduction {
        val current = state.version
        if (current == null || delta.baseVersion != current) {
            return LibraryReduction(state.copy(awaitingSnapshot = true), requestSnapshot = !state.awaitingSnapshot)
        }
        val clips = LinkedHashMap(state.clips)
        for (id in delta.deletes) clips.remove(id)
        for (c in delta.upserts) clips[c.id] = c
        return LibraryReduction(
            state.copy(version = delta.version, clips = clips, pages = delta.pages ?: state.pages),
        )
    }

    /** Reduce any server message; messages other than snapshot/delta leave the state unchanged. */
    fun reduce(state: LibraryState, msg: ServerMsg): LibraryReduction = when (msg) {
        is ServerMsg.LibrarySnapshot -> LibraryReduction(applySnapshot(msg))
        is ServerMsg.LibraryDelta -> applyDelta(state, msg)
        else -> LibraryReduction(state)
    }

    /** Forget the "snapshot requested" flag (e.g. after reconnecting, when the server sends a snapshot anyway). */
    fun resetRequest(state: LibraryState): LibraryState = if (state.awaitingSnapshot) state.copy(awaitingSnapshot = false) else state
}
