// WITH_STDLIB
// WITH_SERIALIZATION
@file:OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)

import kotlinx.serialization.EncodeDefault
import kotlinx.serialization.EncodeDefault.Mode.NEVER
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationStrategy
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.AbstractEncoder
import kotlinx.serialization.modules.EmptySerializersModule
import kotlinx.serialization.modules.SerializersModule

// `@EncodeDefault` overrides the encoder's `shouldEncodeElementDefault`: ALWAYS writes an element
// that holds its default, NEVER omits it.
fun computed() = 3

@Serializable
class Modes(
    @EncodeDefault val bare: Int = 1,
    @EncodeDefault(EncodeDefault.Mode.ALWAYS) val always: Int = computed(),
    @EncodeDefault(NEVER) val never: String = "n",
    @EncodeDefault(mode = EncodeDefault.Mode.NEVER) val neverComputed: Int = computed(),
    @EncodeDefault(NEVER) val neverNull: String? = null,
    val plain: Int = 6,
)

// Records the indices of the elements `serialize` asks to write.
private class WrittenElements(private val defaults: Boolean) : AbstractEncoder() {
    var written = ""
    override val serializersModule: SerializersModule = EmptySerializersModule()
    override fun encodeElement(descriptor: SerialDescriptor, index: Int): Boolean {
        written += index
        return false
    }
    override fun shouldEncodeElementDefault(descriptor: SerialDescriptor, index: Int): Boolean =
        defaults
}

private fun <T> written(serializer: SerializationStrategy<T>, value: T, defaults: Boolean): String {
    val encoder = WrittenElements(defaults)
    serializer.serialize(encoder, value)
    return encoder.written
}

fun box(): String {
    val written = listOf(
        written(Modes.serializer(), Modes(), true),
        written(Modes.serializer(), Modes(), false),
        written(Modes.serializer(), Modes(2, 2, "x", 2, "y", 2), false),
    ).joinToString()
    return if (written == "015, 01, 012345") "OK" else written
}
