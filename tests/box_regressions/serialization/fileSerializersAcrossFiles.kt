// WITH_STDLIB
// WITH_SERIALIZATION
// `@file:UseSerializers` naming serializers another file declares: an object serializer and a
// generic serializer class, at the root of a property type, nullable, and as a type argument.
// FILE: Serializers.kt
import kotlinx.serialization.KSerializer
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder

class Token(val text: String)

class Wrapped<T>(val value: T)

object TokenSerializer : KSerializer<Token> {
    override val descriptor: SerialDescriptor =
        PrimitiveSerialDescriptor("Token", PrimitiveKind.STRING)

    override fun serialize(encoder: Encoder, value: Token) =
        encoder.encodeString("token:" + value.text)

    override fun deserialize(decoder: Decoder): Token =
        Token(decoder.decodeString().substring("token:".length))
}

class WrappedSerializer<T>(private val value: KSerializer<T>) : KSerializer<Wrapped<T>> {
    override val descriptor: SerialDescriptor = value.descriptor

    override fun serialize(encoder: Encoder, value: Wrapped<T>) =
        this.value.serialize(encoder, value.value)

    override fun deserialize(decoder: Decoder): Wrapped<T> = Wrapped(value.deserialize(decoder))
}

// FILE: Main.kt
@file:UseSerializers(TokenSerializer::class, WrappedSerializer::class)

import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationStrategy
import kotlinx.serialization.UseSerializers
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.AbstractDecoder
import kotlinx.serialization.encoding.AbstractEncoder
import kotlinx.serialization.encoding.CompositeDecoder
import kotlinx.serialization.modules.EmptySerializersModule
import kotlinx.serialization.modules.SerializersModule

@Serializable
class Holder(val token: Token, val wrapped: Wrapped<Token>, val number: Wrapped<Int>)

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
    val holder = Holder(Token("a"), Wrapped(Token("b")), Wrapped(1))
    val decoded = read(Holder.serializer(), "token:c", "token:d", 2)
    val written = written(Holder.serializer(), holder) + written(Holder.serializer(), decoded)
    val expected = "token:a;token:b;1;token:c;token:d;2;"
    return if (written == expected) "OK" else written
}
