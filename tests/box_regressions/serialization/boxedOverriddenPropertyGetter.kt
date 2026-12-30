// WITH_STDLIB
// WITH_SERIALIZATION
// A primitive property that overrides a type-parameter one is read through its getter, which
// returns the value boxed on the JVM.
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationStrategy
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.AbstractEncoder
import kotlinx.serialization.modules.EmptySerializersModule
import kotlinx.serialization.modules.SerializersModule

@Serializable
abstract class Timed<T> {
    abstract val t: T
}

@Serializable
class Stamp(override val t: Long) : Timed<Long>()

@Serializable
class Count(override val t: Int = 4) : Timed<Int>()

// Records each value `serialize` writes.
@OptIn(ExperimentalSerializationApi::class)
private class Written(private val defaults: Boolean) : AbstractEncoder() {
    var written = ""
    override val serializersModule: SerializersModule = EmptySerializersModule()
    override fun encodeValue(value: Any) {
        written += "$value;"
    }
    override fun shouldEncodeElementDefault(descriptor: SerialDescriptor, index: Int): Boolean =
        defaults
}

private fun <T> written(serializer: SerializationStrategy<T>, value: T): String {
    val encoder = Written(false)
    serializer.serialize(encoder, value)
    return encoder.written
}

fun box(): String {
    val written = written(Stamp.serializer(), Stamp(3)) +
        written(Count.serializer(), Count()) +
        written(Count.serializer(), Count(5))
    return if (written == "3;5;") "OK" else written
}
