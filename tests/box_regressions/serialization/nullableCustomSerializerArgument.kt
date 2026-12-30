// WITH_STDLIB
// WITH_SERIALIZATION
// A generic serializer a type use names is constructed with the serializers of its type arguments.
// A nullable argument's serializer is the `.nullable` one.
import kotlinx.serialization.KSerializer
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.AbstractEncoder
import kotlinx.serialization.encoding.CompositeEncoder
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.modules.EmptySerializersModule
import kotlinx.serialization.modules.SerializersModule

class Items<E>(val values: List<E>)

class ItemsSerializer<E>(private val element: KSerializer<E>) : KSerializer<Items<E>> {
    private val list = ListSerializer(element)
    override val descriptor: SerialDescriptor = list.descriptor
    override fun serialize(encoder: Encoder, value: Items<E>) = list.serialize(encoder, value.values)
    override fun deserialize(decoder: Decoder): Items<E> = Items(list.deserialize(decoder))
}

@Serializable
class Generic<T : Any>(val typed: @Serializable(with = ItemsSerializer::class) Items<T?>)

@Serializable
class Concrete(@Serializable(with = ItemsSerializer::class) val ints: Items<Int?>)

// Records each value `serialize` writes.
@OptIn(ExperimentalSerializationApi::class)
private class Written : AbstractEncoder() {
    var written = ""
    override val serializersModule: SerializersModule = EmptySerializersModule()
    override fun beginCollection(descriptor: SerialDescriptor, collectionSize: Int): CompositeEncoder {
        written += "[$collectionSize]"
        return this
    }
    override fun encodeValue(value: Any) {
        written += "$value;"
    }
    override fun encodeNull() {
        written += "null;"
    }
}

fun box(): String {
    val encoder = Written()
    Generic.serializer(Int.serializer()).serialize(encoder, Generic(Items(listOf(null, 5))))
    Concrete.serializer().serialize(encoder, Concrete(Items(listOf(7, null))))
    return if (encoder.written == "[2]null;5;[2]7;null;") "OK" else encoder.written
}
