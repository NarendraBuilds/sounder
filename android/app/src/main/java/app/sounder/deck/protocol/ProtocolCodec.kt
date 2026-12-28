package app.sounder.deck.protocol

import kotlinx.serialization.SerializationException
import kotlinx.serialization.descriptors.elementNames
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** Result of decoding one inbound text frame. */
sealed interface Decoded<out T> {
    /** A known message. */
    data class Message<T>(val msg: T) : Decoded<T>

    /** Well-formed JSON with an unknown (or missing) tag; ignore it (forward compatibility). */
    data class Unknown(val tag: String?) : Decoded<Nothing>

    /** Not JSON, or a known tag whose fields do not match the schema. */
    data class Malformed(val reason: String) : Decoded<Nothing>
}

/**
 * JSON codec for the deck protocol. Encodes exactly what Rust serde emits (all fields, explicit nulls,
 * declaration order) and decodes leniently: unknown keys are ignored, unknown enum values fall back to
 * defaults, and unknown `ev`/`op` tags are reported as [Decoded.Unknown] instead of failing.
 */
object ProtocolCodec {
    /** Shared [Json] configuration (also used for persisted records). */
    val json: Json = Json {
        ignoreUnknownKeys = true
        coerceInputValues = true
        encodeDefaults = true
        explicitNulls = true
        isLenient = false
    }

    private val knownEvents: Set<String> =
        ServerMsg.serializer().descriptor.getElementDescriptor(1).elementNames.toSet()

    private val knownOps: Set<String> =
        ClientMsg.serializer().descriptor.getElementDescriptor(1).elementNames.toSet()

    /** Every `ev` tag this client understands. */
    val serverEventTags: Set<String> get() = knownEvents

    /** Every `op` tag this client can send. */
    val clientOpTags: Set<String> get() = knownOps

    /** Encode a client command as one JSON text frame. */
    fun encode(msg: ClientMsg): String = json.encodeToString(ClientMsg.serializer(), msg)

    /** Encode a server event (used by tests and fakes). */
    fun encodeServer(msg: ServerMsg): String = json.encodeToString(ServerMsg.serializer(), msg)

    /** Decode one server frame. Never throws. */
    fun decodeServer(text: String): Decoded<ServerMsg> = decode(text, "ev", knownEvents) {
        json.decodeFromJsonElement(ServerMsg.serializer(), it)
    }

    /** Decode one client frame (used by tests and fakes). Never throws. */
    fun decodeClient(text: String): Decoded<ClientMsg> = decode(text, "op", knownOps) {
        json.decodeFromJsonElement(ClientMsg.serializer(), it)
    }

    private inline fun <T> decode(
        text: String,
        tagKey: String,
        known: Set<String>,
        decodeKnown: (JsonObject) -> T,
    ): Decoded<T> {
        val obj = try {
            json.parseToJsonElement(text) as? JsonObject
        } catch (e: SerializationException) {
            return Decoded.Malformed("invalid JSON: ${e.message}")
        } catch (e: IllegalArgumentException) {
            return Decoded.Malformed("invalid JSON: ${e.message}")
        } ?: return Decoded.Malformed("frame is not a JSON object")

        val tag = (obj[tagKey] as? JsonPrimitive)?.takeIf { it.isString }?.content
        if (tag == null || tag !in known) return Decoded.Unknown(tag)
        return try {
            Decoded.Message(decodeKnown(obj))
        } catch (e: SerializationException) {
            Decoded.Malformed("bad '$tag': ${e.message}")
        } catch (e: IllegalArgumentException) {
            Decoded.Malformed("bad '$tag': ${e.message}")
        }
    }
}
