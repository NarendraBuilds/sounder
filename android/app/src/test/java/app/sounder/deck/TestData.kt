package app.sounder.deck

import app.sounder.deck.client.ServerCredentials
import app.sounder.deck.protocol.DeckClip
import app.sounder.deck.protocol.DeckPage
import app.sounder.deck.protocol.DeckPageKind
import app.sounder.deck.protocol.DeckPreset
import app.sounder.deck.protocol.DeckState
import app.sounder.deck.protocol.FacetDef
import app.sounder.deck.protocol.FacetValue
import app.sounder.deck.protocol.ServerMsg

/** Shared fixtures for JVM tests. */
object TestData {
    /** A valid 64-hex fingerprint. */
    const val FP: String = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"

    /** A different valid fingerprint. */
    const val OTHER_FP: String = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210"

    fun clip(
        id: String,
        name: String = id,
        facets: Map<String, List<String>> = emptyMap(),
        isFavorite: Boolean = false,
        favoriteOrder: Int? = null,
    ): DeckClip = DeckClip(
        id = id,
        name = name,
        emoji = "",
        color = "",
        durationMs = 1000,
        isFavorite = isFavorite,
        favoriteOrder = favoriteOrder,
        facets = facets,
    )

    fun page(id: String, vararg clipIds: String, kind: DeckPageKind = DeckPageKind.Collection): DeckPage =
        DeckPage(id = id, title = id, emoji = "", kind = kind, clipIds = clipIds.toList())

    fun snapshot(
        version: Long,
        clips: List<DeckClip> = emptyList(),
        pages: List<DeckPage> = emptyList(),
        presets: List<DeckPreset> = emptyList(),
        taxonomy: List<FacetDef> = emptyList(),
    ): ServerMsg.LibrarySnapshot = ServerMsg.LibrarySnapshot(version, clips, pages, presets, taxonomy)

    val state: DeckState = DeckState(
        fxEnabled = true,
        presetId = "p_female_natural",
        micMuted = false,
        gateOpen = false,
        soundboardDb = -3.0f,
        voiceDb = 0.0f,
        monitorDb = -6.0f,
        activeProfileId = "pr_valorant",
        activeProfileName = "VALORANT",
    )

    fun creds(
        serverId: String = "srv_1",
        hosts: List<String> = listOf("192.168.1.10"),
        port: Int = 47820,
        fingerprint: String = FP,
        deviceId: String = "d_1",
        token: String = "tok",
        serverName: String = "Gaming Rig",
    ): ServerCredentials = ServerCredentials(
        serverId = serverId,
        serverName = serverName,
        hosts = hosts,
        port = port,
        fingerprint = fingerprint,
        deviceId = deviceId,
        token = token,
        pairedAtMs = 1,
    )

    fun facetDef(
        facet: String,
        vararg values: String,
        shownForCategories: List<String> = emptyList(),
        hidden: Set<String> = emptySet(),
    ): FacetDef = FacetDef(
        facet = facet,
        label = facet.replaceFirstChar { it.uppercase() },
        derived = false,
        multi = true,
        shownForCategories = shownForCategories,
        values = values.map { FacetValue(id = it, label = "Label $it", hiddenByDefault = it in hidden) },
    )
}
