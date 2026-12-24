// WITH_STDLIB
// WITH_SERIALIZATION
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationStrategy
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.CompositeDecoder
import kotlinx.serialization.encoding.CompositeEncoder
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.modules.SerializersModule

// A `Duration` property reaches the runtime's built-in `DurationSerializer`, which writes the ISO-8601
// string through `encodeString`. The hand-written encoder records those tokens, so the program needs no
// `Json` and runs on every lane that links the runtime KLIB.
@OptIn(ExperimentalSerializationApi::class)
private class TokenEncoder : Encoder, CompositeEncoder {
    override val serializersModule: SerializersModule
        get() = error("unused")
    val tokens = mutableListOf<Any?>()

    override fun beginStructure(descriptor: SerialDescriptor): CompositeEncoder = this
    override fun beginCollection(descriptor: SerialDescriptor, collectionSize: Int): CompositeEncoder {
        tokens.add(collectionSize)
        return this
    }
    override fun endStructure(descriptor: SerialDescriptor) {}
    override fun shouldEncodeElementDefault(descriptor: SerialDescriptor, index: Int): Boolean = true
    override fun encodeNotNullMark() {}
    override fun encodeNull() {
        tokens.add(null)
    }
    override fun encodeBoolean(value: Boolean): Unit = error("unused")
    override fun encodeByte(value: Byte): Unit = error("unused")
    override fun encodeShort(value: Short): Unit = error("unused")
    override fun encodeChar(value: Char): Unit = error("unused")
    override fun encodeInt(value: Int): Unit = error("unused")
    override fun encodeLong(value: Long): Unit = error("unused")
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
    override fun encodeIntElement(descriptor: SerialDescriptor, index: Int, value: Int): Unit = error("unused")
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

@OptIn(ExperimentalSerializationApi::class)
private class TokenDecoder(private val tokens: List<Any?>) : Decoder, CompositeDecoder {
    override val serializersModule: SerializersModule
        get() = error("unused")
    private var position = 0

    override fun beginStructure(descriptor: SerialDescriptor): CompositeDecoder = this
    override fun endStructure(descriptor: SerialDescriptor) {}
    override fun decodeSequentially(): Boolean = true
    override fun decodeCollectionSize(descriptor: SerialDescriptor): Int = tokens[position++] as Int
    override fun decodeElementIndex(descriptor: SerialDescriptor): Int = CompositeDecoder.DECODE_DONE
    override fun decodeNotNullMark(): Boolean = tokens[position] != null
    override fun decodeNull(): Nothing? {
        position++
        return null
    }
    override fun decodeBoolean(): Boolean = error("unused")
    override fun decodeByte(): Byte = error("unused")
    override fun decodeShort(): Short = error("unused")
    override fun decodeChar(): Char = error("unused")
    override fun decodeInt(): Int = error("unused")
    override fun decodeLong(): Long = error("unused")
    override fun decodeFloat(): Float = error("unused")
    override fun decodeDouble(): Double = error("unused")
    override fun decodeString(): String = tokens[position++] as String
    override fun decodeEnum(enumDescriptor: SerialDescriptor): Int = error("unused")
    override fun decodeInline(descriptor: SerialDescriptor): Decoder = this
    override fun <T> decodeSerializableValue(deserializer: DeserializationStrategy<T>): T = deserializer.deserialize(this)
    override fun <T : Any> decodeNullableSerializableValue(deserializer: DeserializationStrategy<T?>): T? =
        if (decodeNotNullMark()) deserializer.deserialize(this) else decodeNull()
    override fun decodeBooleanElement(descriptor: SerialDescriptor, index: Int): Boolean = error("unused")
    override fun decodeByteElement(descriptor: SerialDescriptor, index: Int): Byte = error("unused")
    override fun decodeCharElement(descriptor: SerialDescriptor, index: Int): Char = error("unused")
    override fun decodeShortElement(descriptor: SerialDescriptor, index: Int): Short = error("unused")
    override fun decodeIntElement(descriptor: SerialDescriptor, index: Int): Int = error("unused")
    override fun decodeLongElement(descriptor: SerialDescriptor, index: Int): Long = error("unused")
    override fun decodeFloatElement(descriptor: SerialDescriptor, index: Int): Float = error("unused")
    override fun decodeDoubleElement(descriptor: SerialDescriptor, index: Int): Double = error("unused")
    override fun decodeStringElement(descriptor: SerialDescriptor, index: Int): String = tokens[position++] as String
    override fun decodeInlineElement(descriptor: SerialDescriptor, index: Int): Decoder = this
    override fun <T> decodeSerializableElement(descriptor: SerialDescriptor, index: Int, deserializer: DeserializationStrategy<T>, previousValue: T?): T =
        deserializer.deserialize(this)
    override fun <T : Any> decodeNullableSerializableElement(descriptor: SerialDescriptor, index: Int, deserializer: DeserializationStrategy<T?>, previousValue: T?): T? =
        if (decodeNotNullMark()) deserializer.deserialize(this) else decodeNull()
}

private fun <T> roundTrip(serializer: KSerializer<T>, value: T): Pair<T, List<Any?>> {
    val encoder = TokenEncoder()
    serializer.serialize(encoder, value)
    val tokens = encoder.tokens.toList()
    return serializer.deserialize(TokenDecoder(tokens)) to tokens
}

@Serializable
data class Timed(val name: String, val took: Duration)

@Serializable
data class Laps(val laps: List<Duration>, val best: Duration? = null)

fun box(): String {
    val timed = Timed("x", 90.seconds)
    val (timedBack, timedTokens) = roundTrip(Timed.serializer(), timed)
    if (timedTokens != listOf<Any?>("x", "PT1M30S")) return "FAIL timed tokens: $timedTokens"
    if (timedBack != timed) return "FAIL timed round trip: $timedBack"

    val laps = Laps(listOf(1500.milliseconds, 20.milliseconds), 20.milliseconds)
    val (lapsBack, lapsTokens) = roundTrip(Laps.serializer(), laps)
    if (lapsTokens != listOf<Any?>(2, "PT1.500S", "PT0.020S", "PT0.020S")) return "FAIL laps tokens: $lapsTokens"
    if (lapsBack != laps) return "FAIL laps round trip: $lapsBack"

    val noBest = Laps(emptyList())
    val (noBestBack, noBestTokens) = roundTrip(Laps.serializer(), noBest)
    if (noBestTokens != listOf<Any?>(0, null)) return "FAIL null tokens: $noBestTokens"
    if (noBestBack != noBest) return "FAIL null round trip: $noBestBack"
    return "OK"
}
