// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.AbstractDecoder
import kotlinx.serialization.encoding.AbstractEncoder
import kotlinx.serialization.encoding.CompositeDecoder
import kotlinx.serialization.modules.EmptySerializersModule
import kotlinx.serialization.modules.SerializersModule

@Serializable
data class Small(
    val byte: Byte,
    val short: Short,
    val char: Char,
    val defaultedByte: Byte = 2,
    val defaultedShort: Short = 3,
    val defaultedChar: Char = 'd',
    val nullableByte: Byte? = null,
    val nullableShort: Short? = null,
    val nullableChar: Char? = null,
)

object ByteAsItself : KSerializer<Byte> {
    override val descriptor = PrimitiveSerialDescriptor("ByteAsItself", PrimitiveKind.BYTE)

    override fun serialize(encoder: Encoder, value: Byte) = encoder.encodeByte(value)

    override fun deserialize(decoder: Decoder): Byte = decoder.decodeByte()
}

object ShortAsItself : KSerializer<Short> {
    override val descriptor = PrimitiveSerialDescriptor("ShortAsItself", PrimitiveKind.SHORT)

    override fun serialize(encoder: Encoder, value: Short) = encoder.encodeShort(value)

    override fun deserialize(decoder: Decoder): Short = decoder.decodeShort()
}

object CharAsItself : KSerializer<Char> {
    override val descriptor = PrimitiveSerialDescriptor("CharAsItself", PrimitiveKind.CHAR)

    override fun serialize(encoder: Encoder, value: Char) = encoder.encodeChar(value)

    override fun deserialize(decoder: Decoder): Char = decoder.decodeChar()
}

object IntAsItself : KSerializer<Int> {
    override val descriptor = PrimitiveSerialDescriptor("IntAsItself", PrimitiveKind.INT)

    override fun serialize(encoder: Encoder, value: Int) = encoder.encodeInt(value)

    override fun deserialize(decoder: Decoder): Int = decoder.decodeInt()
}

object LongAsItself : KSerializer<Long> {
    override val descriptor = PrimitiveSerialDescriptor("LongAsItself", PrimitiveKind.LONG)

    override fun serialize(encoder: Encoder, value: Long) = encoder.encodeLong(value)

    override fun deserialize(decoder: Decoder): Long = decoder.decodeLong()
}

object BooleanAsItself : KSerializer<Boolean> {
    override val descriptor = PrimitiveSerialDescriptor("BooleanAsItself", PrimitiveKind.BOOLEAN)

    override fun serialize(encoder: Encoder, value: Boolean) = encoder.encodeBoolean(value)

    override fun deserialize(decoder: Decoder): Boolean = decoder.decodeBoolean()
}

object FloatAsItself : KSerializer<Float> {
    override val descriptor = PrimitiveSerialDescriptor("FloatAsItself", PrimitiveKind.FLOAT)

    override fun serialize(encoder: Encoder, value: Float) = encoder.encodeFloat(value)

    override fun deserialize(decoder: Decoder): Float = decoder.decodeFloat()
}

object DoubleAsItself : KSerializer<Double> {
    override val descriptor = PrimitiveSerialDescriptor("DoubleAsItself", PrimitiveKind.DOUBLE)

    override fun serialize(encoder: Encoder, value: Double) = encoder.encodeDouble(value)

    override fun deserialize(decoder: Decoder): Double = decoder.decodeDouble()
}

@Serializable
data class Custom(
    @Serializable(with = ByteAsItself::class) val byte: Byte = 1,
    @Serializable(with = ShortAsItself::class) val short: Short = 2,
    @Serializable(with = CharAsItself::class) val char: Char = 'c',
    @Serializable(with = IntAsItself::class) val int: Int = 4,
    @Serializable(with = LongAsItself::class) val long: Long = 5L,
    @Serializable(with = BooleanAsItself::class) val boolean: Boolean = true,
    @Serializable(with = FloatAsItself::class) val float: Float,
    @Serializable(with = DoubleAsItself::class) val double: Double,
)

@OptIn(ExperimentalSerializationApi::class)
class Recorder(private val values: MutableList<Any?>) : AbstractEncoder() {
    override val serializersModule: SerializersModule = EmptySerializersModule()

    override fun encodeValue(value: Any) {
        values.add(value)
    }

    override fun encodeNull() {
        values.add(null)
    }
}

@OptIn(ExperimentalSerializationApi::class)
class Replayer(private val values: List<Any?>) : AbstractDecoder() {
    private var next = 0
    private var element = 0

    override val serializersModule: SerializersModule = EmptySerializersModule()

    override fun decodeElementIndex(descriptor: SerialDescriptor): Int =
        if (element == descriptor.elementsCount) CompositeDecoder.DECODE_DONE else element++

    override fun decodeValue(): Any = values[next++]!!

    override fun decodeNotNullMark(): Boolean = values[next] != null

    override fun decodeNull(): Nothing? {
        next++
        return null
    }
}

fun box(): String {
    val written = Small(1, 2, 'c', 4, 5, 'f', 7, 8, 'i')
    val values = mutableListOf<Any?>()
    Recorder(values).encodeSerializableValue(Small.serializer(), written)
    val read = Replayer(values).decodeSerializableValue(Small.serializer())
    if (read != written) return "$values $read"

    val custom = Custom(8, 9, 'x', 10, 11L, false, 12f, 13.0)
    val customValues = mutableListOf<Any?>()
    Recorder(customValues).encodeSerializableValue(Custom.serializer(), custom)
    val customRead = Replayer(customValues).decodeSerializableValue(Custom.serializer())
    return if (customRead == custom) "OK" else "$customValues $customRead"
}
