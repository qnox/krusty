// WITH_STDLIB
// WITH_SERIALIZATION
@file:OptIn(ExperimentalSerializationApi::class)

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.AbstractDecoder
import kotlinx.serialization.encoding.AbstractEncoder
import kotlinx.serialization.encoding.CompositeDecoder
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.modules.EmptySerializersModule
import kotlinx.serialization.modules.SerializersModule

// A serializer CLASS a property or its type names is constructed once per serializable class and
// reused; a serializer object is read where it is used.
class Boxed(val value: Int)
class Crate<T>(val content: T)

class BoxedSerializer : KSerializer<Boxed> {
    override val descriptor: SerialDescriptor = PrimitiveSerialDescriptor("Boxed", PrimitiveKind.INT)
    override fun serialize(encoder: Encoder, value: Boxed) = encoder.encodeInt(value.value)
    override fun deserialize(decoder: Decoder): Boxed = Boxed(decoder.decodeInt())
}

object BoxedObjectSerializer : KSerializer<Boxed> {
    override val descriptor: SerialDescriptor = PrimitiveSerialDescriptor("Shared", PrimitiveKind.INT)
    override fun serialize(encoder: Encoder, value: Boxed) = encoder.encodeInt(value.value + 100)
    override fun deserialize(decoder: Decoder): Boxed = Boxed(decoder.decodeInt() - 100)
}

class CrateSerializer<T>(private val content: KSerializer<T>) : KSerializer<Crate<T>> {
    override val descriptor: SerialDescriptor = content.descriptor
    override fun serialize(encoder: Encoder, value: Crate<T>) = content.serialize(encoder, value.content)
    override fun deserialize(decoder: Decoder): Crate<T> = Crate(content.deserialize(decoder))
}

@Serializable
class Holder(
    @Serializable(with = BoxedSerializer::class) val property: Boxed,
    val type: @Serializable(with = BoxedSerializer::class) Boxed,
    @Serializable(with = CrateSerializer::class) val crate: Crate<Int>,
    @Serializable(with = BoxedSerializer::class) val missing: Boxed?,
    @Serializable(with = BoxedObjectSerializer::class) val shared: Boxed,
)

private class Recorder : AbstractEncoder() {
    override val serializersModule: SerializersModule = EmptySerializersModule()
    val values = mutableListOf<Int?>()
    override fun encodeValue(value: Any) {
        values.add(value as Int)
    }
    override fun encodeNull() {
        values.add(null)
    }
}

private class Replayer(private val values: List<Int?>) : AbstractDecoder() {
    override val serializersModule: SerializersModule = EmptySerializersModule()
    private var next = 0
    override fun decodeSequentially(): Boolean = true
    override fun decodeElementIndex(descriptor: SerialDescriptor): Int = CompositeDecoder.DECODE_DONE
    override fun decodeInt(): Int = values[next++]!!
    override fun decodeNotNullMark(): Boolean {
        if (values[next] != null) return true
        next++
        return false
    }
}

fun box(): String {
    val recorder = Recorder()
    Holder.serializer().serialize(
        recorder,
        Holder(Boxed(1), Boxed(2), Crate(3), null, Boxed(4)),
    )
    if (recorder.values != listOf<Int?>(1, 2, 3, null, 104)) return "FAIL encode: ${recorder.values}"
    val read = Holder.serializer().deserialize(Replayer(recorder.values))
    val values = listOf(read.property.value, read.type.value, read.crate.content, read.shared.value)
    return if (values == listOf(1, 2, 3, 4) && read.missing == null) "OK" else "FAIL decode: $values"
}
