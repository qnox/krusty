// WITH_STDLIB
// WITH_SERIALIZATION
@file:OptIn(ExperimentalSerializationApi::class)
@file:UseSerializers(BoxedSerializer::class, CrateSerializer::class)

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.UseSerializers
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.AbstractEncoder
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.modules.EmptySerializersModule
import kotlinx.serialization.modules.SerializersModule

// A generic serializer class a file applies to every type it serves: each occurrence constructs it
// with the serializer of that occurrence's own type argument.
class Boxed(val value: Int)
class Crate<T>(val content: T)

class BoxedSerializer : KSerializer<Boxed> {
    override val descriptor: SerialDescriptor = PrimitiveSerialDescriptor("Boxed", PrimitiveKind.INT)
    override fun serialize(encoder: Encoder, value: Boxed) = encoder.encodeInt(value.value)
    override fun deserialize(decoder: Decoder): Boxed = Boxed(decoder.decodeInt())
}

class CrateSerializer<T>(private val content: KSerializer<T>) : KSerializer<Crate<T>> {
    override val descriptor: SerialDescriptor = content.descriptor
    override fun serialize(encoder: Encoder, value: Crate<T>) {
        encoder.encodeString("crate")
        content.serialize(encoder, value.content)
    }
    override fun deserialize(decoder: Decoder): Crate<T> = Crate(content.deserialize(decoder))
}

@Serializable
class Holder(
    val boxed: Boxed,
    val crate: Crate<Boxed>,
    val crates: List<Crate<Int>>,
    val missing: Crate<String>?,
)

private class Recorder : AbstractEncoder() {
    override val serializersModule: SerializersModule = EmptySerializersModule()
    val tokens = StringBuilder()
    override fun encodeValue(value: Any) {
        tokens.append(value).append(';')
    }
    override fun encodeNull() {
        tokens.append("null;")
    }
}

fun box(): String {
    val recorder = Recorder()
    Holder.serializer().serialize(
        recorder,
        Holder(Boxed(1), Crate(Boxed(2)), listOf(Crate(3), Crate(4)), null),
    )
    val tokens = recorder.tokens.toString()
    return if (tokens == "1;crate;2;crate;3;crate;4;null;") "OK" else "FAIL: $tokens"
}
