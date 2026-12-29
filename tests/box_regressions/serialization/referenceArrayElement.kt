// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationStrategy
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.AbstractEncoder
import kotlinx.serialization.modules.EmptySerializersModule
import kotlinx.serialization.modules.SerializersModule

// An `Array<T>` element's serializer is constructed over the element's class literal.
@Serializable
class Names(val a: Array<String>, val b: Array<Array<String?>>)

@OptIn(ExperimentalSerializationApi::class)
private class Recorder : AbstractEncoder() {
    val values = StringBuilder()
    override val serializersModule: SerializersModule = EmptySerializersModule()
    override fun encodeElement(descriptor: SerialDescriptor, index: Int): Boolean = true
    override fun encodeNull() {
        values.append("null;")
    }
    override fun encodeValue(value: Any) {
        values.append(value).append(';')
    }
}

private fun <T> written(serializer: SerializationStrategy<T>, value: T): String {
    val encoder = Recorder()
    serializer.serialize(encoder, value)
    return encoder.values.toString()
}

fun box(): String {
    val written = written(Names.serializer(), Names(arrayOf("x", "y"), arrayOf(arrayOf("z", null))))
    return if (written == "x;y;z;null;") "OK" else written
}
