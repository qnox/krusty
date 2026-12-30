// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Contextual
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationStrategy
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.CompositeEncoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.modules.SerializersModule
import kotlinx.serialization.modules.contextual

// `@Contextual` written on a property's TYPE (`val at: @Contextual Stamp`) marks that type contextual,
// as `@Contextual val at: Stamp` marks the property: its serializer is the run-time
// `ContextualSerializer`, resolved from the encoder's `SerializersModule`. The same marker works on
// a collection's type argument.
@OptIn(ExperimentalSerializationApi::class)
private class RecordingEncoder(private val encodeDefaults: Boolean) : Encoder, CompositeEncoder {
    override val serializersModule: SerializersModule =
        SerializersModule { contextual(StampSerializer) }
    val tokens = mutableListOf<Any?>()

    override fun beginStructure(descriptor: SerialDescriptor): CompositeEncoder = this
    override fun beginCollection(descriptor: SerialDescriptor, collectionSize: Int): CompositeEncoder {
        tokens.add(collectionSize)
        return this
    }
    override fun endStructure(descriptor: SerialDescriptor) {}
    override fun shouldEncodeElementDefault(descriptor: SerialDescriptor, index: Int): Boolean = encodeDefaults
    override fun encodeNotNullMark() {}
    override fun encodeNull() {
        tokens.add(null)
    }
    override fun encodeBoolean(value: Boolean): Unit = error("unused")
    override fun encodeByte(value: Byte): Unit = error("unused")
    override fun encodeShort(value: Short): Unit = error("unused")
    override fun encodeChar(value: Char): Unit = error("unused")
    override fun encodeInt(value: Int): Unit = error("unused")
    override fun encodeLong(value: Long) {
        tokens.add(value)
    }
    override fun encodeFloat(value: Float): Unit = error("unused")
    override fun encodeDouble(value: Double): Unit = error("unused")
    override fun encodeString(value: String) {
        tokens.add(value)
    }
    override fun encodeEnum(enumDescriptor: SerialDescriptor, index: Int): Unit = error("unused")
    override fun encodeInline(descriptor: SerialDescriptor): Encoder = this
    override fun <T> encodeSerializableValue(serializer: SerializationStrategy<T>, value: T) {
        serializer.serialize(this, value)
    }
    override fun <T : Any> encodeNullableSerializableValue(serializer: SerializationStrategy<T>, value: T?) {
        if (value == null) encodeNull() else serializer.serialize(this, value)
    }
    override fun encodeBooleanElement(descriptor: SerialDescriptor, index: Int, value: Boolean): Unit = error("unused")
    override fun encodeByteElement(descriptor: SerialDescriptor, index: Int, value: Byte): Unit = error("unused")
    override fun encodeShortElement(descriptor: SerialDescriptor, index: Int, value: Short): Unit = error("unused")
    override fun encodeCharElement(descriptor: SerialDescriptor, index: Int, value: Char): Unit = error("unused")
    override fun encodeIntElement(descriptor: SerialDescriptor, index: Int, value: Int) {
        tokens.add("$index=$value")
    }
    override fun encodeLongElement(descriptor: SerialDescriptor, index: Int, value: Long): Unit = error("unused")
    override fun encodeFloatElement(descriptor: SerialDescriptor, index: Int, value: Float): Unit = error("unused")
    override fun encodeDoubleElement(descriptor: SerialDescriptor, index: Int, value: Double): Unit = error("unused")
    override fun encodeStringElement(descriptor: SerialDescriptor, index: Int, value: String) {
        tokens.add(value)
    }
    override fun encodeInlineElement(descriptor: SerialDescriptor, index: Int): Encoder = this
    override fun <T> encodeSerializableElement(descriptor: SerialDescriptor, index: Int, serializer: SerializationStrategy<T>, value: T) {
        serializer.serialize(this, value)
    }
    override fun <T : Any> encodeNullableSerializableElement(descriptor: SerialDescriptor, index: Int, serializer: SerializationStrategy<T>, value: T?) {
        if (value == null) encodeNull() else serializer.serialize(this, value)
    }
}

class Stamp(val millis: Long)

object StampSerializer : KSerializer<Stamp> {
    override val descriptor: SerialDescriptor = PrimitiveSerialDescriptor("Stamp", PrimitiveKind.LONG)
    override fun serialize(encoder: Encoder, value: Stamp) = encoder.encodeLong(value.millis)
    override fun deserialize(decoder: Decoder): Stamp = Stamp(decoder.decodeLong())
}

@Serializable
data class Event(val name: String, val at: @Contextual Stamp)

@Serializable
data class Series(val stamps: List<@Contextual Stamp>)

fun box(): String {
    val event = RecordingEncoder(false)
    Event.serializer().serialize(event, Event("x", Stamp(42)))
    if (event.tokens != listOf<Any?>("x", 42L)) return "FAIL property: ${event.tokens}"
    val series = RecordingEncoder(false)
    Series.serializer().serialize(series, Series(listOf(Stamp(1), Stamp(2))))
    if (series.tokens != listOf<Any?>(2, 1L, 2L)) return "FAIL argument: ${series.tokens}"
    return "OK"
}
