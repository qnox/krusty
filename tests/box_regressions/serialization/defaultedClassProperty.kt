// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationStrategy
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.CompositeEncoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.modules.SerializersModule

// A property of a class type with a default is written only where it differs from the default
// by `equals` or where the encoder asks for defaults; the generated `serialize` asks the encoder
// first and then compares the two references structurally, as the source `value.origin != default`.
@OptIn(ExperimentalSerializationApi::class)
private class RecordingEncoder(private val encodeDefaults: Boolean) : Encoder, CompositeEncoder {
    override val serializersModule: SerializersModule
        get() = error("unused")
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
    override fun encodeIntElement(descriptor: SerialDescriptor, index: Int, value: Int) {
        tokens.add("$index=$value")
    }
    override fun encodeLongElement(descriptor: SerialDescriptor, index: Int, value: Long): Unit = error("unused")
    override fun encodeFloatElement(descriptor: SerialDescriptor, index: Int, value: Float) {
        tokens.add("$index=$value")
    }
    override fun encodeDoubleElement(descriptor: SerialDescriptor, index: Int, value: Double) {
        tokens.add("$index=$value")
    }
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


@Serializable
data class Point(val x: Int, val y: Int)

@Serializable
data class Marker(val label: Int, val at: Point = Point(0, 0))

// A floating-point property is compared with its default by `Double.compare` and `Float.compare`,
// not by IEEE equality: `-0.0` differs from the default `0.0` and `NaN` equals the default `NaN`.
@Serializable
class Reading(val level: Double = 0.0, val ratio: Float = Float.NaN)

// The default of a property declared as a sealed class is an object, a subclass of the declared type:
// the comparison reads both sides as `Object`, so neither is cast to the declared class first.
@Serializable
sealed class Access {
    @Serializable
    data object Plain : Access()

    @Serializable
    data object Admin : Access()
}

@Serializable
data class Account(val name: String, val access: Access = Access.Plain)

private fun writtenAccount(value: Account): List<Any?> {
    val encoder = RecordingEncoder(false)
    Account.serializer().serialize(encoder, value)
    return encoder.tokens.toList()
}

private fun writtenReading(value: Reading): List<Any?> {
    val encoder = RecordingEncoder(false)
    Reading.serializer().serialize(encoder, value)
    return encoder.tokens.toList()
}

private fun written(value: Marker, encodeDefaults: Boolean): List<Any?> {
    val encoder = RecordingEncoder(encodeDefaults)
    Marker.serializer().serialize(encoder, value)
    return encoder.tokens.toList()
}

fun box(): String {
    val atDefault = written(Marker(1), false)
    if (atDefault != listOf<Any?>("0=1")) return "FAIL default omitted: $atDefault"
    val equalButDistinct = written(Marker(1, Point(0, 0)), false)
    if (equalButDistinct != listOf<Any?>("0=1")) return "FAIL equal copy omitted: $equalButDistinct"
    val changed = written(Marker(1, Point(2, 3)), false)
    if (changed != listOf<Any?>("0=1", "0=2", "1=3")) return "FAIL changed written: $changed"
    val forced = written(Marker(1), true)
    if (forced != listOf<Any?>("0=1", "0=0", "1=0")) return "FAIL defaults forced: $forced"
    val negativeZero = writtenReading(Reading(-0.0))
    if (negativeZero != listOf<Any?>("0=-0.0")) return "FAIL negative zero written: $negativeZero"
    val allDefault = writtenReading(Reading())
    if (allDefault != listOf<Any?>()) return "FAIL default reading omitted: $allDefault"
    val nanDefault = writtenReading(Reading(0.0, Float.NaN))
    if (nanDefault != listOf<Any?>()) return "FAIL NaN default omitted: $nanDefault"
    val changedRatio = writtenReading(Reading(0.0, 1.5f))
    if (changedRatio != listOf<Any?>("1=1.5")) return "FAIL changed ratio written: $changedRatio"
    val plainAccess = writtenAccount(Account("a"))
    if (plainAccess != listOf<Any?>("a")) return "FAIL object default omitted: $plainAccess"
    val adminAccess = writtenAccount(Account("a", Access.Admin))
    if (adminAccess != listOf<Any?>("a", "Access.Admin")) return "FAIL object changed written: $adminAccess"
    return "OK"
}
