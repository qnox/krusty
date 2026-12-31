// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationStrategy
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.CompositeEncoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.modules.SerializersModule

// A property with a default is written only where it differs from the default or where the encoder
// asks for defaults; the generated `serialize` asks the encoder first and compares afterwards.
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


@Serializable
data class Settings(val volume: Int, val brightness: Int = 5)

// A reference property is compared with its default by equality, not identity.
@Serializable
data class Labels(val id: Int, val label: String = "a", val note: String? = null, val tags: List<String> = emptyList())

private fun written(value: Labels): List<Any?> {
    val encoder = RecordingEncoder(false)
    Labels.serializer().serialize(encoder, value)
    return encoder.tokens.toList()
}

private fun written(value: Settings, encodeDefaults: Boolean): List<Any?> {
    val encoder = RecordingEncoder(encodeDefaults)
    Settings.serializer().serialize(encoder, value)
    return encoder.tokens.toList()
}

fun box(): String {
    val atDefault = written(Settings(1), false)
    if (atDefault != listOf<Any?>("0=1")) return "FAIL default omitted: $atDefault"
    val changed = written(Settings(1, 7), false)
    if (changed != listOf<Any?>("0=1", "1=7")) return "FAIL changed written: $changed"
    val forced = written(Settings(1), true)
    if (forced != listOf<Any?>("0=1", "1=5")) return "FAIL defaults forced: $forced"
    val defaultLabels = written(Labels(1, StringBuilder("a").toString(), null, mutableListOf<String>()))
    if (defaultLabels != listOf<Any?>("0=1")) return "FAIL equal references omitted: $defaultLabels"
    val changedLabels = written(Labels(1, "b", "c", listOf("d")))
    if (changedLabels != listOf<Any?>("0=1", "b", "c", 1, "d")) return "FAIL changed references written: $changedLabels"
    return "OK"
}
