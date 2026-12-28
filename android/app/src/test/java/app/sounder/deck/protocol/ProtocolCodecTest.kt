package app.sounder.deck.protocol

import app.sounder.deck.TestData
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class ProtocolCodecTest {

    private fun server(text: String): ServerMsg = when (val d = ProtocolCodec.decodeServer(text)) {
        is Decoded.Message -> d.msg
        else -> {
            fail("expected a message, got $d for $text")
            throw AssertionError()
        }
    }

    private fun client(text: String): ClientMsg = when (val d = ProtocolCodec.decodeClient(text)) {
        is Decoded.Message -> d.msg
        else -> {
            fail("expected a message, got $d for $text")
            throw AssertionError()
        }
    }

    private fun tree(s: String): JsonElement = Json.parseToJsonElement(s)

    // ---- exact examples from docs/PROTOCOL.md ----

    @Test
    fun `pair op encodes exactly like the protocol example`() {
        val json = """{"op":"pair","pairingCode":"ABCD2345","deviceName":"Pixel 8","platform":"android 15","proto":1,"appVersion":"1.0.0"}"""
        val msg = ClientMsg.Pair("ABCD2345", "Pixel 8", "android 15", 1, "1.0.0")
        assertEquals(json, ProtocolCodec.encode(msg))
        assertEquals(msg, client(json))
    }

    @Test
    fun `hello op encodes exactly like the protocol example`() {
        val json = """{"op":"hello","deviceId":"d_7f…","token":"…","proto":1,"appVersion":"1.0.0"}"""
        val msg = ClientMsg.Hello("d_7f…", "…", 1, "1.0.0")
        assertEquals(json, ProtocolCodec.encode(msg))
        assertEquals(msg, client(json))
    }

    @Test
    fun `play op encodes exactly like the protocol example`() {
        val json = """{"op":"play","clipId":"c_9b…"}"""
        assertEquals(json, ProtocolCodec.encode(ClientMsg.Play("c_9b…")))
        assertEquals(ClientMsg.Play("c_9b…"), client(json))
    }

    @Test
    fun `paired event decodes from the protocol example`() {
        val json = """{"ev":"paired","deviceId":"d_…","token":"<base64url 32 bytes>","serverId":"srv_…","serverName":"…"}"""
        val msg = server(json)
        assertEquals(ServerMsg.Paired("d_…", "<base64url 32 bytes>", "srv_…", "…"), msg)
        assertEquals(json, ProtocolCodec.encodeServer(msg))
    }

    @Test
    fun `welcome event decodes from the protocol example`() {
        val json = """{"ev":"welcome","serverId":"srv_1a…","serverName":"Gaming Rig","proto":1,"appVersion":"0.1.0","deviceId":"d_7f…"}"""
        val msg = server(json)
        assertEquals(ServerMsg.Welcome("srv_1a…", "Gaming Rig", 1, "0.1.0", "d_7f…"), msg)
        assertEquals(json, ProtocolCodec.encodeServer(msg))
    }

    @Test
    fun `state event is flattened and matches the protocol example`() {
        val json = """{"ev":"state","fxEnabled":true,"presetId":"p_female_natural","micMuted":false,"gateOpen":false,"soundboardDb":-3.0,"voiceDb":0.0,"monitorDb":-6.0,"activeProfileId":"pr_valorant","activeProfileName":"VALORANT"}"""
        val msg = server(json)
        assertTrue(msg is ServerMsg.State)
        assertEquals(TestData.state, (msg as ServerMsg.State).toDeckState())
        assertEquals(json, ProtocolCodec.encodeServer(ServerMsg.State.of(TestData.state)))
    }

    @Test
    fun `state event without an active profile uses explicit nulls`() {
        val json = """{"ev":"state","fxEnabled":false,"presetId":"p_off","micMuted":true,"gateOpen":true,"soundboardDb":0.0,"voiceDb":-12.5,"monitorDb":-60.0,"activeProfileId":null,"activeProfileName":null}"""
        val msg = server(json) as ServerMsg.State
        assertNull(msg.activeProfileId)
        assertNull(msg.activeProfileName)
        assertEquals(-12.5f, msg.voiceDb)
        assertEquals(json, ProtocolCodec.encodeServer(msg))
    }

    @Test
    fun `playback events decode from the protocol example`() {
        val playing = """{"ev":"playback","clipId":"c_9b…","state":"playing","posMs":0,"durMs":1800}"""
        val stopped = """{"ev":"playback","clipId":"c_9b…","state":"stopped","posMs":1800,"durMs":1800}"""
        assertEquals(ServerMsg.Playback("c_9b…", PlaybackState.Playing, 0, 1800), server(playing))
        assertEquals(ServerMsg.Playback("c_9b…", PlaybackState.Stopped, 1800, 1800), server(stopped))
        assertEquals(playing, ProtocolCodec.encodeServer(server(playing)))
        assertEquals(stopped, ProtocolCodec.encodeServer(server(stopped)))
    }

    @Test
    fun `library snapshot with full clip shape decodes`() {
        val json = """
            {"ev":"librarySnapshot","version":42,
             "clips":[{"id":"c_1","name":"Bruh","emoji":"😐","color":"#ff8800","durationMs":1800,"isFavorite":true,
                       "favoriteOrder":0,"playbackMode":"holdToPlay","hotkey":"Ctrl+Alt+1","contentRating":"mild",
                       "misleading":false,"facets":{"category":["meme"],"mood":["funny","awkward"]}}],
             "pages":[{"id":"favorites","title":"Favorites","emoji":"⭐","kind":"favorites","clipIds":["c_1"]}],
             "presets":[{"id":"p_female_natural","name":"Female (natural)","emoji":"👩"}],
             "taxonomy":[{"facet":"mood","label":"Mood","derived":false,"multi":true,"shownForCategories":[],
                          "values":[{"id":"funny","label":"Funny","emoji":null,"description":null,"hiddenByDefault":false}]}]}
        """.trimIndent()
        val msg = server(json) as ServerMsg.LibrarySnapshot
        assertEquals(42L, msg.version)
        val clip = msg.clips.single()
        assertEquals("c_1", clip.id)
        assertEquals(PlaybackMode.HoldToPlay, clip.playbackMode)
        assertEquals(ContentRating.Mild, clip.contentRating)
        assertEquals("Ctrl+Alt+1", clip.hotkey)
        assertEquals(0, clip.favoriteOrder)
        assertEquals(listOf("funny", "awkward"), clip.facets["mood"])
        assertEquals(DeckPageKind.Favorites, msg.pages.single().kind)
        assertEquals("Female (natural)", msg.presets.single().name)
        assertEquals("Funny", msg.taxonomy.single().values.single().label)
        // Re-encoding yields the same JSON tree.
        assertEquals(tree(json), tree(ProtocolCodec.encodeServer(msg)))
    }

    @Test
    fun `library delta with and without pages`() {
        val noPages = """{"ev":"libraryDelta","baseVersion":1,"version":2,"upserts":[],"deletes":["c_x"],"pages":null}"""
        val d = server(noPages) as ServerMsg.LibraryDelta
        assertNull(d.pages)
        assertEquals(listOf("c_x"), d.deletes)
        assertEquals(noPages, ProtocolCodec.encodeServer(d))

        val withPages = """{"ev":"libraryDelta","baseVersion":2,"version":3,"upserts":[],"deletes":[],"pages":[]}"""
        assertEquals(emptyList<DeckPage>(), (server(withPages) as ServerMsg.LibraryDelta).pages)
    }

    @Test
    fun `error event keeps an explicit null request id`() {
        val json = """{"ev":"error","code":"unauthorized","message":"bad token","requestId":null}"""
        val msg = server(json) as ServerMsg.Error
        assertEquals(ErrorCode.Unauthorized, msg.code)
        assertEquals(json, ProtocolCodec.encodeServer(msg))
    }

    // ---- round trips ----

    @Test
    fun `every client op round-trips`() {
        val all = listOf(
            ClientMsg.Hello("d", "t", 1, "1.0.0"),
            ClientMsg.Pair("ABCD2345", "Pixel", "android 15", 1, "1.0.0"),
            ClientMsg.Ping(1_700_000_000_123),
            ClientMsg.Play("c"),
            ClientMsg.Release("c"),
            ClientMsg.Stop("c"),
            ClientMsg.StopAll,
            ClientMsg.Panic,
            ClientMsg.SetPreset("p"),
            ClientMsg.SetFx(true),
            ClientMsg.SetMicMuted(false),
            ClientMsg.SetVolume(VolumeTarget.Monitor, -6.5f),
            ClientMsg.ToggleFavorite("c"),
            ClientMsg.ReorderFavorites(listOf("a", "b")),
            ClientMsg.Query(
                "q1",
                ClipQuery(
                    text = "bruh",
                    facets = mapOf("mood" to listOf("funny")),
                    sort = SortOrder.MostPlayed,
                    limit = 50,
                    visibility = Visibility(showExplicit = true),
                ),
            ),
            ClientMsg.Preview("r1", "c"),
            ClientMsg.RequestSnapshot,
        )
        for (msg in all) assertEquals(msg, client(ProtocolCodec.encode(msg)))
        val tags = all.map { tree(ProtocolCodec.encode(it)).let { t -> (t as kotlinx.serialization.json.JsonObject)["op"].toString().trim('"') } }
        assertEquals(ProtocolCodec.clientOpTags, tags.toSet())
    }

    @Test
    fun `every server event round-trips`() {
        val all = listOf(
            ServerMsg.Welcome("s", "n", 1, "0.1.0", "d"),
            ServerMsg.Paired("d", "t", "s", "n"),
            ServerMsg.Error(ErrorCode.UnknownClip, "nope", "r1"),
            ServerMsg.Pong(1, 2),
            TestData.snapshot(7, listOf(TestData.clip("a")), listOf(TestData.page("p", "a"))),
            ServerMsg.LibraryDelta(7, 8, listOf(TestData.clip("b")), listOf("a"), listOf(TestData.page("p", "b"))),
            ServerMsg.Playback("a", PlaybackState.Queued, 0, 10),
            ServerMsg.State.of(TestData.state),
            ServerMsg.QueryResult("q", listOf("a"), 1),
            ServerMsg.PreviewData("r", "a", "audio/wav", "UklGRg=="),
            ServerMsg.RateLimited("a", 1500),
            ServerMsg.ShowPage("favorites"),
            ServerMsg.Revoked,
        )
        for (msg in all) assertEquals(msg, server(ProtocolCodec.encodeServer(msg)))
        val tags = all.map { (tree(ProtocolCodec.encodeServer(it)) as kotlinx.serialization.json.JsonObject)["ev"].toString().trim('"') }
        assertEquals(ProtocolCodec.serverEventTags, tags.toSet())
    }

    @Test
    fun `simple ops encode to their exact shapes`() {
        assertEquals("""{"op":"stopAll"}""", ProtocolCodec.encode(ClientMsg.StopAll))
        assertEquals("""{"op":"panic"}""", ProtocolCodec.encode(ClientMsg.Panic))
        assertEquals("""{"op":"requestSnapshot"}""", ProtocolCodec.encode(ClientMsg.RequestSnapshot))
        assertEquals("""{"op":"ping","ts":1234}""", ProtocolCodec.encode(ClientMsg.Ping(1234)))
        assertEquals("""{"op":"setVolume","target":"soundboard","db":-3.0}""", ProtocolCodec.encode(ClientMsg.SetVolume(VolumeTarget.Soundboard, -3f)))
        assertEquals("""{"op":"reorderFavorites","clipIds":["b","a"]}""", ProtocolCodec.encode(ClientMsg.ReorderFavorites(listOf("b", "a"))))
        assertEquals("""{"op":"setMicMuted","muted":true}""", ProtocolCodec.encode(ClientMsg.SetMicMuted(true)))
        assertEquals("""{"ev":"revoked"}""", ProtocolCodec.encodeServer(ServerMsg.Revoked))
    }

    @Test
    fun `query op encodes every ClipQuery field like serde`() {
        val json = ProtocolCodec.encode(ClientMsg.Query("q1", ClipQuery()))
        assertEquals(
            """{"op":"query","requestId":"q1","query":{"text":null,"facets":{},"collectionId":null,"sort":"relevance","limit":null,"offset":null,"visibility":null}}""",
            json,
        )
    }

    // ---- leniency ----

    @Test
    fun `unknown events are reported as Unknown`() {
        assertEquals(Decoded.Unknown("hologram"), ProtocolCodec.decodeServer("""{"ev":"hologram","x":1}"""))
        assertEquals(Decoded.Unknown(null), ProtocolCodec.decodeServer("""{"x":1}"""))
        assertEquals(Decoded.Unknown(null), ProtocolCodec.decodeServer("""{"ev":5}"""))
        assertEquals(Decoded.Unknown("teleport"), ProtocolCodec.decodeClient("""{"op":"teleport"}"""))
    }

    @Test
    fun `malformed frames never throw`() {
        val bad = listOf("", "not json", "[1,2]", "42", "\"str\"", "{", """{"ev":"welcome"}""", """{"ev":"pong","ts":"x","serverTs":1}""")
        for (text in bad) {
            val d = ProtocolCodec.decodeServer(text)
            assertTrue("$text -> $d", d is Decoded.Malformed)
        }
    }

    @Test
    fun `unknown keys are ignored`() {
        val json = """{"ev":"showPage","pageId":"p1","futureField":{"nested":[1,2,3]}}"""
        assertEquals(ServerMsg.ShowPage("p1"), server(json))
        val clipJson = """{"ev":"libraryDelta","baseVersion":1,"version":2,"upserts":[{"id":"c","name":"n","emoji":"","color":"","durationMs":1,"isFavorite":false,"favoriteOrder":null,"playbackMode":"loop","hotkey":null,"contentRating":"clean","misleading":true,"facets":{},"waveform":[0.1]}],"deletes":[],"pages":null}"""
        val delta = server(clipJson) as ServerMsg.LibraryDelta
        assertEquals(PlaybackMode.Loop, delta.upserts.single().playbackMode)
        assertTrue(delta.upserts.single().misleading)
    }

    @Test
    fun `unknown enum values fall back to defaults`() {
        val json = """{"ev":"playback","clipId":"c","state":"buffering","posMs":5,"durMs":10}"""
        assertEquals(PlaybackState.Stopped, (server(json) as ServerMsg.Playback).state)

        val clip = """{"ev":"libraryDelta","baseVersion":1,"version":2,"upserts":[{"id":"c","name":"n","playbackMode":"granular","contentRating":"spicy","facets":{"newFacet":["x"]}}],"deletes":[]}"""
        val c = (server(clip) as ServerMsg.LibraryDelta).upserts.single()
        assertEquals(PlaybackMode.PlayRestart, c.playbackMode)
        assertEquals(ContentRating.Clean, c.contentRating)
        assertEquals(listOf("x"), c.facets["newFacet"])

        val err = """{"ev":"error","code":"quotaExceeded","message":"m","requestId":null}"""
        assertEquals(ErrorCode.Internal, (server(err) as ServerMsg.Error).code)
    }

    @Test
    fun `missing optional fields use defaults`() {
        val json = """{"ev":"rateLimited","clipId":"c"}"""
        assertEquals(ServerMsg.RateLimited("c", 0), server(json))
        val preview = """{"ev":"previewData","requestId":"r","clipId":"c","dataB64":"AA=="}"""
        assertEquals("audio/wav", (server(preview) as ServerMsg.PreviewData).mime)
    }

    @Test
    fun `facet keys map back to known facets`() {
        assertEquals(Facet.MemeType, Facet.fromKey("memeType"))
        assertEquals(Facet.ContentRating, Facet.fromKey("contentRating"))
        assertNull(Facet.fromKey("brandNew"))
        assertEquals(15, Facet.entries.map { it.key }.toSet().size)
    }

    @Test
    fun `protocol constants match the shared model`() {
        assertEquals(1, PROTOCOL_VERSION)
        assertEquals(47820, DEFAULT_PORT)
        assertEquals(4401, CloseCodes.UNAUTHORIZED)
        assertEquals(4403, CloseCodes.REVOKED)
        assertEquals(4426, CloseCodes.PROTOCOL_MISMATCH)
        assertEquals(1001, CloseCodes.GOING_AWAY)
    }
}
