// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationStrategy
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.AbstractEncoder
import kotlinx.serialization.modules.EmptySerializersModule
import kotlinx.serialization.modules.SerializersModule

// An array element with a default is omitted when its contents equal the default's, and the
// unsigned arrays have runtime serializers like the signed ones.
@Serializable
class Bytes(val a: ByteArray = byteArrayOf(1, 2))

@Serializable
class Strings(val a: Array<String> = arrayOf("x"))

@Serializable
class Nested(val a: Array<IntArray> = arrayOf(intArrayOf(1)))

@Serializable
class Absent(val a: Array<String>? = null)

@OptIn(ExperimentalUnsignedTypes::class)
@Serializable
class Unsigned(val a: UIntArray = uintArrayOf(1u))

// Records which elements `serialize` asks to write, without writing their values.
@OptIn(ExperimentalSerializationApi::class)
private class WrittenElements : AbstractEncoder() {
    var written = 0
    override val serializersModule: SerializersModule = EmptySerializersModule()
    override fun encodeElement(descriptor: SerialDescriptor, index: Int): Boolean {
        written++
        return false
    }
    override fun shouldEncodeElementDefault(descriptor: SerialDescriptor, index: Int): Boolean = false
}

private fun <T> written(serializer: SerializationStrategy<T>, value: T): Int {
    val encoder = WrittenElements()
    serializer.serialize(encoder, value)
    return encoder.written
}

@OptIn(ExperimentalUnsignedTypes::class)
fun box(): String {
    val written = listOf(
        written(Bytes.serializer(), Bytes()),
        written(Bytes.serializer(), Bytes(byteArrayOf(5))),
        written(Strings.serializer(), Strings(arrayOf("x"))),
        written(Strings.serializer(), Strings(arrayOf("z"))),
        written(Nested.serializer(), Nested(arrayOf(intArrayOf(1)))),
        written(Nested.serializer(), Nested(arrayOf(intArrayOf(2)))),
        written(Absent.serializer(), Absent()),
        written(Absent.serializer(), Absent(arrayOf("a"))),
        written(Unsigned.serializer(), Unsigned()),
        written(Unsigned.serializer(), Unsigned(uintArrayOf(5u))),
    ).joinToString("")
    return if (written == "0101010101") "OK" else written
}
