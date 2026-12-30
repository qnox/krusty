// WITH_STDLIB
// WITH_SERIALIZATION
// A serializable subclass writes and reads the elements of a serializable superclass another file
// declares, through that class's generated members.
// FILE: Bases.kt
import kotlinx.serialization.Serializable

@Serializable
open class Numbered(val id: Int) {
    constructor(digits: String) : this(digits.length)
}

@Serializable
abstract class Tagged(val tag: String) : Numbered(2)

@Serializable
open class Held<T>(val held: T)

// Gives its own superclass one of its type parameters.
@Serializable
open class Middle<A, B>(val a: A, val b: B) : Held<B>(b)

// FILE: Main.kt
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationStrategy
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.AbstractDecoder
import kotlinx.serialization.encoding.AbstractEncoder
import kotlinx.serialization.encoding.CompositeDecoder
import kotlinx.serialization.modules.EmptySerializersModule
import kotlinx.serialization.modules.SerializersModule

@Serializable
class Leaf(val name: String) : Numbered(7)

@Serializable
class Named(val size: Long) : Tagged("t")

@Serializable
class Holder(val count: Int) : Held<String>("h")

@Serializable
class Chained : Middle<Int, String>(2, "q")

// Records each value `serialize` writes.
@OptIn(ExperimentalSerializationApi::class)
private class Written : AbstractEncoder() {
    var written = ""
    override val serializersModule: SerializersModule = EmptySerializersModule()
    override fun encodeValue(value: Any) {
        written += "$value;"
    }
}

// Yields the given values to `deserialize`, one element after another.
@OptIn(ExperimentalSerializationApi::class)
private class Yielding(private val values: List<Any>) : AbstractDecoder() {
    private var next = 0
    override val serializersModule: SerializersModule = EmptySerializersModule()
    override fun decodeElementIndex(descriptor: SerialDescriptor): Int =
        if (next == values.size) CompositeDecoder.DECODE_DONE else next
    override fun decodeInt(): Int = values[next++] as Int
    override fun decodeLong(): Long = values[next++] as Long
    override fun decodeString(): String = values[next++] as String
}

private fun <T> written(serializer: SerializationStrategy<T>, value: T): String {
    val encoder = Written()
    serializer.serialize(encoder, value)
    return encoder.written
}

private fun <T> read(serializer: DeserializationStrategy<T>, vararg values: Any): T =
    serializer.deserialize(Yielding(values.toList()))

fun box(): String {
    val leaf = read(Leaf.serializer(), 5, "n")
    val named = read(Named.serializer(), 3, "u", 9L)
    val holder = read(Holder.serializer(), "g", 4)
    val chained = read(Chained.serializer(), "z", 3, "y")
    val written = written(Leaf.serializer(), Leaf("a")) +
        written(Leaf.serializer(), leaf) +
        written(Named.serializer(), Named(1L)) +
        written(Named.serializer(), named) +
        written(Holder.serializer(), Holder(8)) +
        written(Holder.serializer(), holder) +
        written(Chained.serializer(), Chained()) +
        written(Chained.serializer(), chained)
    return if (written == "7;a;5;n;2;t;1;3;u;9;h;8;g;4;q;2;q;z;3;y;") "OK" else written
}
